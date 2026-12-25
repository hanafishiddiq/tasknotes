import init, { Core, give_files_back, take_files, type Ask } from "./core/tasknotes";
import type { AccountEvent, AccountStatus } from "../lib/account-api";
import type { Asked, Told } from "./messages";

/** How long a tab waits for the copy another tab is letting go of. */
const LOCK_WAIT_MS = 1_500;
/** A page out of sight sends what waits for up to this long before it closes its copy. */
const LAST_SENDS_MS = 5_000;
const REQUEST_TIMEOUT_MS = 30_000;
/** A quiet feed is asked for a sign of life this often, and given this long to answer. */
const PING_EVERY_MS = 20_000;
const PONG_WAIT_MS = 8_000;
const LOCK = "tasknotes-copy";

const sleep = (ms: number) => new Promise<void>((done) => { setTimeout(done, ms); });

/** Something waited for: `fire` ends every wait under way. */
class Bell {
  private waiting = new Set<() => void>();

  fire() {
    const all = [...this.waiting];
    this.waiting.clear();
    for (const done of all) done();
  }

  /** Until it rings, or `ms` passed. */
  wait(ms?: number): Promise<void> {
    return new Promise((resolve) => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const done = () => {
        clearTimeout(timer);
        this.waiting.delete(done);
        resolve();
      };
      this.waiting.add(done);
      if (ms !== undefined) timer = setTimeout(done, ms);
    });
  }
}

/** The engine's next step (`then_text` in crates/tasknotes-web). */
interface Then { now?: true; retry?: number; pause?: number; stop?: true }

interface Reply { status: number; retryAfter: number | undefined; body: Uint8Array }

async function send(ask: Ask): Promise<Reply> {
  const headers: Record<string, string> = {};
  const { method, path, content_type: type, body } = ask;
  ask.free();
  if (type) headers["Content-Type"] = type;
  const response = await fetch(path, {
    method, headers, body: body as Uint8Array<ArrayBuffer> | undefined, cache: "no-store",
    signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
  });
  const seconds = Number(response.headers.get("Retry-After") ?? NaN);
  return {
    status: response.status,
    retryAfter: Number.isFinite(seconds) ? seconds : undefined,
    body: new Uint8Array(await response.arrayBuffer()),
  };
}

/** One open copy, and the two jobs that keep it in step with the Account. */
class Live {
  readonly core: Core;
  readonly kept: boolean;
  status: AccountStatus;
  over = false;
  private readonly ended: (() => void)[] = [];
  /** A change waits to be sent. */
  private readonly changed = new Bell();
  /** Try the Account again now. */
  private readonly poked = new Bell();
  private lost: ReturnType<typeof setInterval> | undefined;

  constructor(core: Core, kept: boolean) {
    this.core = core;
    this.kept = kept;
    this.status = JSON.parse(core.status()) as AccountStatus;
  }

  start() {
    void this.sending();
    void this.following();
  }

  heard(event: AccountEvent) {
    if (event.kind !== "status") return;
    const more = event.status.pending > this.status.pending || (this.status.loading && !event.status.loading);
    this.status = event.status;
    if (more) this.changed.fire();
  }

  whenOver(call: () => void) {
    this.ended.push(call);
  }

  poke() {
    this.poked.fire();
    this.changed.fire();
  }

  /** Until nothing waits to be sent, or `ms` passed. */
  async drained(ms: number, stillWanted: () => boolean) {
    const until = Date.now() + ms;
    while (this.status.pending > 0 && !this.status.offline && Date.now() < until && stillWanted()) await sleep(50);
  }

  /** Ends both jobs and closes the copy. */
  close(remove: boolean) {
    this.over = true;
    for (const call of this.ended) call();
    clearInterval(this.lost);
    this.poke();
    this.core.close(remove);
  }

  /** The grace passes on its own while the feed is down. */
  private down(down: boolean) {
    clearInterval(this.lost);
    this.lost = down && !this.over ? setInterval(() => { if (!this.over) this.core.publish_status(); }, 1_000) : undefined;
  }

  /** Waits as the engine says; false when the job is over. */
  private async then(text: string, early: Bell): Promise<boolean> {
    const then = JSON.parse(text) as Then;
    if (then.stop) return false;
    const ms = then.retry ?? then.pause;
    if (ms !== undefined) await (then.retry !== undefined ? early : this.poked).wait(ms);
    return !this.over;
  }

  private async sending() {
    while (!this.over) {
      const ask = this.core.outgoing();
      if (!ask) {
        await this.changed.wait();
        continue;
      }
      let then: string;
      try {
        const reply = await send(ask);
        if (this.over) return;
        then = this.core.sent(reply.status, reply.retryAfter, reply.body);
      } catch (error) {
        if (this.over) return;
        if (error instanceof WebAssembly.RuntimeError) throw error;
        then = this.core.not_sent(String(error));
      }
      if (!(await this.then(then, this.changed))) return;
    }
  }

  private async following() {
    this.down(true);
    while (!this.over) {
      const next = this.core.follow();
      const ask = next.ask();
      const { feed, then: wait } = next;
      next.free();
      let then: string;
      if (ask) {
        try {
          const reply = await send(ask);
          if (this.over) return;
          then = this.core.rows(reply.status, reply.retryAfter, reply.body);
        } catch (error) {
          if (this.over) return;
          if (error instanceof WebAssembly.RuntimeError) throw error;
          then = this.core.ended(undefined, undefined, new Uint8Array());
        }
      } else if (feed) {
        then = await this.feed(feed);
        this.down(true);
      } else {
        then = wait ?? "{}";
      }
      if (!(await this.then(then, this.poked))) return;
    }
  }

  /** Reads the feed until it ends; what to do then. */
  private async feed(path: string): Promise<string> {
    const socket = new WebSocket(new URL(path, location.origin.replace(/^http/, "ws")));
    let opened = false;
    let then: string | undefined;
    let heardAt = 0;
    let end = () => {};
    const over = new Promise<void>((resolve) => { end = resolve; });
    let awaited: ReturnType<typeof setTimeout> | undefined;
    // A network that went away does not always close the socket: a feed that
    // does not answer is given up.
    const ping = () => {
      if (!opened || awaited !== undefined) return;
      try { socket.send("ping"); } catch { end(); return; }
      awaited = setTimeout(end, PONG_WAIT_MS);
    };
    const opening = setTimeout(end, REQUEST_TIMEOUT_MS);
    const pinging = setInterval(() => { if (Date.now() - heardAt >= PING_EVERY_MS) ping(); }, PING_EVERY_MS / 4);
    const unpoke = this.onPoke(() => (this.over ? end() : ping()));
    socket.onopen = () => {
      opened = true;
      heardAt = Date.now();
      clearTimeout(opening);
      if (this.over) return;
      this.down(false);
      this.core.following();
      this.changed.fire();
    };
    socket.onmessage = ({ data }) => {
      heardAt = Date.now();
      clearTimeout(awaited);
      awaited = undefined;
      if (this.over || then !== undefined || data === "pong") return;
      then = this.core.heard(String(data));
      if (then !== undefined) end();
    };
    socket.onclose = end;
    socket.onerror = end;
    await over;
    clearTimeout(opening);
    clearTimeout(awaited);
    clearInterval(pinging);
    unpoke();
    socket.onopen = socket.onmessage = socket.onclose = socket.onerror = null;
    socket.close();
    if (this.over) return `{"stop":true}`;
    if (then !== undefined) return then;
    return this.whyEnded(opened);
  }

  /** A browser does not say why a WebSocket was refused; the same address answers a plain request. */
  private async whyEnded(opened: boolean): Promise<string> {
    if (!opened) {
      try {
        const response = await fetch("/v1/me", { cache: "no-store", signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS) });
        const body = new Uint8Array(await response.arrayBuffer());
        if (!this.over) return this.core.ended(response.status, undefined, body);
      } catch {
        // No answer either: the network is gone.
      }
    }
    return this.over ? `{"stop":true}` : this.core.ended(undefined, undefined, new Uint8Array());
  }

  /** Calls `check` at each poke until the answer is called. */
  private onPoke(check: () => void): () => void {
    let on = true;
    void (async () => {
      while (on) {
        await this.poked.wait();
        if (on) check();
        if (this.over) return;
      }
    })();
    return () => { on = false; };
  }
}

/**
 * The worker's side of the website: opens the signed-in Account's copy when
 * the page is shown, answers the window's commands from it, and lets go of
 * its file when the page is out of sight, so another tab (or this one,
 * after the phone woke) can take it. A tab that cannot have the file works
 * from a copy in memory.
 */
export class Keeper {
  private readonly tell: (told: Told, transfer?: Transferable[]) => void;
  private loading: Promise<unknown> | null = null;
  private want: { account: string; device: string } | null = null;
  private shown = true;
  private live: Live | null = null;
  private readonly opened = new Bell();
  private adjusting: Promise<void> | null = null;
  private letGo: (() => void) | null = null;
  /** Another tab held the file when this one last asked for it. */
  private busy = false;
  /** The window has shown this Account: a copy built anew must be whole before it answers. */
  private wasWhole = false;

  constructor(tell: (told: Told, transfer?: Transferable[]) => void) {
    this.tell = tell;
    // On its way while the page asks who is signed in.
    void this.loaded().catch(() => {});
  }

  /** The core's wasm; a download that failed is tried again. */
  private async loaded() {
    for (;;) {
      this.loading ??= init();
      try {
        await this.loading;
        return;
      } catch (error) {
        this.loading = null;
        if (error instanceof WebAssembly.CompileError || error instanceof WebAssembly.LinkError) throw error;
        await sleep(2_000);
      }
    }
  }

  /** The engine's own events (`tasknotesHost.heard`). */
  heard(json: string) {
    const event = JSON.parse(json) as AccountEvent;
    this.live?.heard(event);
    if (event.kind === "status" && !event.status.loading) {
      this.wasWhole = true;
      this.opened.fire();
    }
    this.tell({ tell: "event", event });
  }

  async take(asked: Asked) {
    switch (asked.do) {
      case "open":
        this.want = { account: asked.account, device: asked.device };
        await this.adjust();
        if (asked.timeZone && this.live) void this.tellTimeZone(this.live, asked.timeZone);
        break;
      case "shown":
        this.shown = asked.shown;
        this.live?.poke();
        await this.adjust();
        break;
      case "online":
        this.live?.poke();
        break;
      case "forget":
        await this.answer(asked.id, () => this.forget(asked.account));
        break;
      case "call":
        await this.answer(asked.id, () => this.call(asked));
        break;
    }
  }

  private async answer(id: number, run: () => Promise<Partial<Extract<Told, { tell: "answer" }>>>) {
    try {
      const answer = await run();
      const bytes = answer.value;
      this.tell({ tell: "answer", id, ...answer }, bytes instanceof ArrayBuffer ? [bytes] : []);
    } catch (error) {
      if (error instanceof WebAssembly.RuntimeError) throw error;
      this.tell({ tell: "answer", id, error: error instanceof Error ? error.message : String(error) });
    }
  }

  // --- Opening and closing ------------------------------------------------

  /** Makes the open copy the one wanted now. One at a time; the last wish wins. */
  private adjust(): Promise<void> {
    this.adjusting ??= (async () => {
      // Not before `adjusting` holds this very promise, or a wish with nothing to do would keep it for good.
      await null;
      try {
        for (;;) {
          if (this.want && this.shown && !this.live) await this.open(this.want);
          else if (this.live && (!this.want || (!this.shown && this.live.kept))) {
            const live = this.live;
            // Seen again meanwhile: nothing to close.
            if (this.want) await live.drained(LAST_SENDS_MS, () => !this.shown);
            if (this.want && this.shown) continue;
            this.close(false);
          } else return;
        }
      } finally {
        this.adjusting = null;
      }
    })();
    return this.adjusting;
  }

  private async open(want: NonNullable<Keeper["want"]>) {
    await this.loaded();
    const kept = await this.takeFile();
    let core: Core;
    try {
      core = new Core(want.account, want.device, kept);
    } catch (error) {
      if (!kept || error instanceof WebAssembly.RuntimeError) throw error;
      // The file cannot be read: it stays as it is, and this tab works from memory.
      console.error("Tasknotes could not open the copy this browser keeps", error);
      this.giveFile();
      core = new Core(want.account, want.device, false);
    }
    const live = new Live(core, kept && this.letGo !== null);
    this.live = live;
    const { status } = live;
    if (!status.loading) this.wasWhole = true;
    this.opened.fire();
    this.tell({ tell: "opened", status });
    live.start();
    if (!live.kept) void this.takeOver(live);
  }

  /**
   * A copy in memory because another tab held the file: once that tab lets
   * go, this one works from the file as well, or it would be read only
   * Offline for as long as it is open.
   */
  private async takeOver(live: Live) {
    if (!navigator.locks || !this.busy) return;
    const giveUp = new AbortController();
    live.whenOver(() => giveUp.abort());
    const held = await this.lock(giveUp.signal);
    if (!held) return;
    // What this tab changed goes to the Account first: it is only here.
    while (this.live === live && this.shown && live.status.pending > 0) await sleep(200);
    held();
    // `adjust` opens the copy again, now with the file free.
    if (this.live !== live || !this.shown) return;
    this.close(false);
    await this.adjust();
  }

  private close(remove: boolean) {
    const live = this.live;
    this.live = null;
    live?.close(remove);
    this.giveFile();
  }

  /** Holds the lock on the file until the answer is called; null when `signal` came first. */
  private lock(signal: AbortSignal): Promise<(() => void) | null> {
    return new Promise((resolve) => {
      navigator.locks.request(LOCK, { signal },
        () => new Promise<void>((release) => { resolve(release); })).catch(() => resolve(null));
    });
  }

  /** The browser's file system, once no other tab holds it; false where there is none. */
  private async takeFile(): Promise<boolean> {
    this.busy = false;
    if (!navigator.locks || !navigator.storage?.getDirectory) return false;
    const held = await this.lock(AbortSignal.timeout(LOCK_WAIT_MS));
    if (!held) {
      this.busy = true;
      return false;
    }
    try {
      await take_files();
      this.letGo = held;
      return true;
    } catch (error) {
      if (error instanceof WebAssembly.RuntimeError) throw error;
      // A private window has no such files.
      console.info("Tasknotes keeps this tab's copy in memory", error);
      held();
      return false;
    }
  }

  private giveFile() {
    if (!this.letGo) return;
    try { give_files_back(); } finally {
      this.letGo();
      this.letGo = null;
    }
  }

  /** The person signed out here or elsewhere. */
  private async forget(account: string) {
    if (this.want?.account === account) this.want = null;
    await this.adjusting;
    const had = this.live;
    if (had) this.close(true);
    // This tab worked from memory: the kept file may still be there.
    if (!had?.kept) {
      await this.loaded();
      if (await this.takeFile()) {
        try {
          new Core(account, "", true).close(true);
        } finally {
          this.giveFile();
        }
      }
    }
    this.wasWhole = false;
    return {};
  }

  // --- The window's commands ----------------------------------------------

  /** The open copy, waiting for it while the page comes back. */
  private async core(): Promise<Core> {
    while (!this.live || (this.wasWhole && this.live.status.loading && !this.live.kept)) {
      await this.opened.wait(1_000);
    }
    return this.live.core;
  }

  private async call({ command, args, bytes, headers }: Extract<Asked, { do: "call" }>) {
    const core = await this.core();
    switch (command) {
      case "add_task_image":
        return { json: core.add_image(headers!["task-id"], headers!["media-type"], bytes!) };
      case "stage_task_image":
        return { value: core.stage_image(headers!["media-type"], bytes!) };
      case "read_task_image":
        return { value: (await this.image(core, (JSON.parse(args) as { id: string }).id)).buffer as ArrayBuffer };
      case "export_markdown": {
        const { includePrivateNotes } = JSON.parse(args) as { includePrivateNotes: boolean };
        // The copy may close and open again while an image is on its way.
        for (const id of core.images_elsewhere()) await this.image(await this.core(), id);
        const whole = await this.core();
        const name = whole.export_name(true, zone());
        const exported = whole.export_markdown(name, includePrivateNotes);
        const summary = JSON.parse(exported.summary) as object;
        return { value: { name, summary, file: new Blob([exported.bytes() as Uint8Array<ArrayBuffer>], { type: "application/zip" }) } };
      }
      case "export_name":
        return { value: core.export_name(false, zone()) };
      default: {
        const json = await this.onceWhole(core, (open) => open.call(command, args));
        if (json === undefined) throw new Error(`Tasknotes on the web has no ${command}`);
        return { json };
      }
    }
  }

  /**
   * The window shows the first Tasks before the last ones are here, and the
   * engine takes no change until they are: a change made meanwhile waits for
   * them, rather than being refused to the person.
   */
  private async onceWhole<T>(core: Core, ask: (core: Core) => T): Promise<T> {
    try {
      return ask(core);
    } catch (error) {
      const live = this.live;
      if (error instanceof WebAssembly.RuntimeError || live?.core !== core || !live.status.loading) throw error;
      while (!live.over && live.status.loading) {
        if (live.status.offline) throw error;
        await this.opened.wait(1_000);
      }
      return ask(await this.core());
    }
  }

  /** An image's bytes, fetched and kept when the copy has only described it. */
  private async image(core: Core, id: string): Promise<Uint8Array> {
    const bytes = await this.onceWhole(core, (open) => open.image(id));
    if (bytes) return bytes;
    const reply = await send((await this.core()).image_ask(id));
    return (await this.core()).keep_image(id, reply.status, reply.body);
  }

  /** An Account no device has told its time zone yet gets this one. A travelling Mac follows its own. */
  private async tellTimeZone(live: Live, timeZone: string) {
    while (!live.over && live.status.loading) await this.opened.wait(1_000);
    if (live.over) return;
    try {
      live.core.tell_time_zone(timeZone);
    } catch {
      // Told by the next visit.
    }
  }
}

function zone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}
