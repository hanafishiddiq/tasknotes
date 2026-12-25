import "./phone.css";
import type { InvokeArgs, InvokeOptions, Transport, UnlistenFn } from "../lib/transport";
import { ACCOUNT_EVENT, type AccountEvent, type AccountInfo, type AccountState, type AccountStatus } from "../lib/account-api";
import type { ExportFormat, ExportSummary, SnapshotEntry } from "../lib/data-api";
import { QUIT_REQUESTED } from "../lib/quit";
import { deviceName } from "./device";
import { dropLastWords, keepLastWords, saveLastWords } from "./last-words";
import type { Asked, Told } from "./messages";

/** The Account this browser is signed in to, so a visit opens its copy without asking first. */
const KEPT_ACCOUNT = "tasknotes.account";
/** When the page last started over because the core stopped. */
const STARTED_OVER = "tasknotes.started-over";
/** How long the open Notes may take to save once the page goes out of sight. */
const SAVE_WAIT_MS = 1_000;
const ASK_AGAIN_MS = 3_000;
/** How long the window stays blank before it says it is opening the Account. */
const OPENING_MS = 1_500;

class SignedOut extends Error {}

function keptAccount(): AccountInfo | null {
  try {
    return JSON.parse(window.localStorage.getItem(KEPT_ACCOUNT) ?? "null") as AccountInfo | null;
  } catch {
    return null;
  }
}

function keepAccount(account: AccountInfo | null) {
  try {
    if (account) window.localStorage.setItem(KEPT_ACCOUNT, JSON.stringify(account));
    else window.localStorage.removeItem(KEPT_ACCOUNT);
  } catch {
    // Without storage each visit asks who is signed in.
  }
}

/** One request to the Account, with the website's cookie. Its refusals read as the Mac app's do. */
async function online(method: string, path: string, body?: unknown): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(path, {
      method, cache: "no-store",
      headers: body === undefined ? undefined : { "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new Error("Tasknotes could not reach your Account. Check your internet connection and try again.");
  }
  if (response.ok) return response;
  if (response.status === 401) throw new SignedOut("Sign in to Tasknotes to see your Tasks and Notes");
  const refusal = await response.json().catch(() => null) as { error?: { message?: string } } | null;
  throw new Error(refusal?.error?.message ?? "Your Account could not answer. Please try again.");
}

async function field<T>(response: Promise<Response>, name?: string): Promise<T> {
  const answer = await (await response).json() as Record<string, unknown>;
  return (name ? answer[name] : answer) as T;
}

function save(file: Blob, name: string) {
  const url = URL.createObjectURL(file);
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/**
 * The website's way to the core (batch 6, Ticket 04): the same commands as
 * the desktop's, answered by the core in a Web Worker, or by the Account
 * itself for what the Mac also asks it (sign-out, Agent Keys, Snapshots).
 */
class Site {
  private readonly worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  private readonly waiting = new Map<number, { resolve: (value: never) => void; reject: (why: string) => void }>();
  private readonly hears = new Map<string, Set<(event: { payload: never }) => unknown>>();
  private nextId = 1;
  private account: AccountInfo | null = null;
  private status: AccountStatus | null = null;
  private known: Promise<void> | null = null;
  /** On the way to Google: a reload would call that off. */
  private leaving = false;
  /** Another Account is signed in: this page starts again as theirs. */
  private switching = false;
  /** The Note the worker is saving now. */
  private savingNote: { command: string; args: Record<string, unknown> } | null = null;
  private settled = false;
  private statusKnown: () => void = () => {};
  private hiding = 0;

  constructor() {
    this.worker.onmessage = ({ data }: MessageEvent<Told>) => this.told(data);
    this.worker.onerror = () => this.startOver();
    document.addEventListener("visibilitychange", () => this.shownChanged());
    window.addEventListener("pagehide", () => this.shownChanged(true));
    window.addEventListener("pageshow", () => this.shownChanged());
    window.addEventListener("online", () => this.ask({ do: "online" }));
    // Changes that live only in this tab would go with it.
    // A Note still being typed saves first: the worker may be gone before it could.
    window.addEventListener("beforeunload", (event) => {
      if (this.switching) return;
      const before = this.waiting.size;
      this.saveNotes(0);
      const saving = this.waiting.size > before;
      if (saving || (this.status && !this.status.kept && this.status.pending > 0)) event.preventDefault();
    });
  }

  private ask(asked: Asked, transfer: Transferable[] = []) {
    this.worker.postMessage(asked, transfer);
  }

  private told(told: Told) {
    switch (told.tell) {
      case "answer": {
        const asked = this.waiting.get(told.id);
        this.waiting.delete(told.id);
        if (told.error !== undefined) asked?.reject(told.error);
        else asked?.resolve((told.json === undefined ? told.value : JSON.parse(told.json)) as never);
        break;
      }
      case "opened":
        this.setStatus(told.status);
        this.emit(ACCOUNT_EVENT, { kind: "status", status: told.status } satisfies AccountEvent);
        if (this.account && !this.savingNote) {
          void saveLastWords(this.account.id, (command, args) => this.core(command, args),
            (event) => this.emit(ACCOUNT_EVENT, event));
        }
        break;
      case "event":
        // Signed out, or signed in as someone else in another tab: the Account says which.
        if (told.event.kind === "signedOut") void this.askWho();
        else {
          if (told.event.kind === "status") this.setStatus(told.event.status);
          this.emit(ACCOUNT_EVENT, told.event);
        }
        break;
      case "broken":
        this.startOver();
        break;
    }
  }

  private setStatus(status: AccountStatus) {
    this.status = status;
    this.statusKnown();
  }

  /** The core cannot go on: a new page opens the copy again, at most once a minute. */
  private startOver() {
    if (this.leaving) return;
    try {
      if (Date.now() - Number(window.sessionStorage.getItem(STARTED_OVER) ?? 0) < 60_000) return;
      window.sessionStorage.setItem(STARTED_OVER, String(Date.now()));
    } catch {
      return;
    }
    window.location.reload();
  }

  private emit(event: string, payload: unknown): number {
    const hearing = this.hears.get(event);
    for (const handler of [...hearing ?? []]) handler({ payload: payload as never });
    return hearing?.size ?? 0;
  }

  listen<T>(event: string, handler: (event: { payload: T }) => unknown): Promise<UnlistenFn> {
    const hearing = this.hears.get(event) ?? new Set();
    this.hears.set(event, hearing.add(handler as never));
    return Promise.resolve(() => { hearing.delete(handler as never); });
  }

  /**
   * Out of sight is the last a phone may say: the open Notes save first, as
   * before the Mac app quits, then the worker sends what waits and lets go
   * of the copy's file.
   */
  private shownChanged(leaving = false) {
    this.hiding += 1;
    if (!leaving && document.visibilityState === "visible") {
      this.ask({ do: "shown", shown: true });
      return;
    }
    const ticket = this.hiding;
    if (this.saveNotes(ticket) === 0) this.hidden(ticket);
    else window.setTimeout(() => this.hidden(ticket), SAVE_WAIT_MS);
  }

  /** Has the open Notes save, and keeps what the worker has not answered yet: the page may end here. */
  private saveNotes(ticket: number): number {
    const heard = this.emit(QUIT_REQUESTED, ticket);
    if (this.account && this.savingNote) keepLastWords(this.account.id, this.savingNote.command, this.savingNote.args);
    return heard;
  }

  private hidden(ticket: number) {
    if (ticket === this.hiding) this.ask({ do: "shown", shown: false });
  }

  // --- The Account ----------------------------------------------------------

  /** `asked`: the Account itself said this just now, so what it lacks may be told to it. */
  private open(account: AccountInfo, asked: boolean) {
    this.account = account;
    keepAccount(account);
    const { timeZone } = Intl.DateTimeFormat().resolvedOptions();
    this.ask({
      do: "open", account: account.id, device: deviceName(navigator.userAgent, navigator.maxTouchPoints),
      timeZone: asked && account.time_zone === null ? timeZone : null,
    });
  }

  /** Who is signed in, from the Account itself; asked until it answers. */
  private async askWho(): Promise<void> {
    for (;;) {
      try {
        const account = await field<AccountInfo>(online("GET", "/v1/me"), "account");
        const other = this.account && this.account.id !== account.id ? this.account : null;
        if (other) {
          // All that shows is the other Account's: nothing of it may stay beside this one's.
          this.switching = true;
          await this.forget(other.id);
          keepAccount(account);
          window.location.reload();
          return new Promise(() => {});
        }
        this.open(account, true);
        return;
      } catch (error) {
        if (error instanceof SignedOut) {
          await this.signedOut();
          return;
        }
        await new Promise((again) => window.setTimeout(again, ASK_AGAIN_MS));
      }
    }
  }

  private async signedOut() {
    const { account } = this;
    this.account = null;
    this.status = null;
    keepAccount(null);
    if (account) await this.forget(account.id).catch(() => {});
    this.emit(ACCOUNT_EVENT, { kind: "signedOut" } satisfies AccountEvent);
  }

  private forget(account: string): Promise<void> {
    return this.answered((id) => this.ask({ do: "forget", id, account }));
  }

  /** Resolves once it is known who is signed in, and how their copy is. */
  private async start(): Promise<void> {
    const status = new Promise<void>((resolve) => { this.statusKnown = resolve; });
    // This browser knows its Account: its copy opens while the Account is asked.
    const kept = keptAccount();
    if (kept) this.open(kept, false);
    const who = this.askWho().then(() => (this.account ? status : undefined));
    await (kept ? Promise.race([status, who]) : who);
    this.settled = true;
    this.emit(ACCOUNT_EVENT, { kind: "opened" } satisfies AccountEvent);
  }

  private async state(): Promise<AccountState> {
    this.known ??= this.start();
    await Promise.race([this.known, new Promise((late) => window.setTimeout(late, OPENING_MS))]);
    return this.view();
  }

  private view(): AccountState {
    return {
      opening: !this.settled, signedIn: this.account !== null, account: this.account, origin: window.location.origin,
      status: this.status, canMove: false, moved: null,
    };
  }

  private db(path: string): string {
    if (!this.account) throw new Error("Sign in to Tasknotes to see your Tasks and Notes");
    return `/v1/db/${encodeURIComponent(this.account.id)}/${path}`;
  }

  // --- Commands ---------------------------------------------------------------

  private answered<T>(ask: (id: number) => void): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const id = this.nextId++;
      this.waiting.set(id, { resolve: resolve as (value: never) => void, reject });
      ask(id);
    });
  }

  /** The core's own commands, in the worker. */
  private core<T>(command: string, args: InvokeArgs = {}, options?: InvokeOptions): Promise<T> {
    const bytes = args instanceof Uint8Array ? args : undefined;
    return this.answered<T>((id) => this.ask({
      do: "call", id, command, args: bytes ? "null" : JSON.stringify(args), bytes,
      headers: options?.headers as Record<string, string> | undefined,
    }, bytes ? [bytes.buffer] : []));
  }

  async call(command: string, args: Record<string, unknown> = {}, options?: InvokeOptions): Promise<unknown> {
    switch (command) {
      case "account_state":
        return this.state();
      case "sign_in":
        this.leaving = true;
        window.location.assign("/signin");
        // The page is leaving; nothing more is said here.
        return new Promise(() => {});
      case "sign_out":
        await online("POST", "/signout").catch((error) => { if (!(error instanceof SignedOut)) throw error; });
        await this.signedOut();
        return this.view();
      case "set_display_name": {
        const account = await field<AccountInfo>(online("PATCH", "/v1/me", { display_name: args.name }), "account");
        this.account = account;
        keepAccount(account);
        return account;
      }
      case "list_agent_keys":
        return field(online("GET", "/v1/keys"), "keys");
      case "create_agent_key":
        return field(online("POST", "/v1/keys", { name: args.name }));
      case "revoke_agent_key":
        await online("DELETE", `/v1/keys/${encodeURIComponent(String(args.id))}`);
        return null;
      case "list_snapshots":
        return field(online("GET", this.db("snapshots")), "snapshots");
      case "take_snapshot":
        return field(online("POST", this.db("snapshots")));
      case "restore_snapshot": {
        const id = String(args.id);
        const restored = (await field<SnapshotEntry[]>(online("GET", this.db("snapshots")), "snapshots"))
          .find((entry) => entry.id === id);
        if (!restored) throw new Error("No such Snapshot");
        const path = this.db(`snapshots/${encodeURIComponent(id)}/restore`);
        return { restored, preRestore: await field<SnapshotEntry>(online("POST", path), "pre_restore") };
      }
      case "export_data":
        return this.exportData(args.format as ExportFormat, Boolean(args.includePrivateNotes));
      case "quit_ready":
        if (args.proceed) this.hidden(args.ticket as number);
        return null;
      // A restore rebuilds the copy by itself: nothing to adopt.
      case "adopt_restored_data":
      case "take_launch_notice":
        return null;
      case "create_note":
      case "update_note":
        return this.saveNote(command, args);
      default:
        return this.core(command, args, options);
    }
  }

  private async saveNote(command: string, args: Record<string, unknown>): Promise<unknown> {
    const saving = { command, args };
    this.savingNote = saving;
    try {
      return await this.core(command, args);
    } finally {
      if (this.savingNote === saving) this.savingNote = null;
      dropLastWords();
    }
  }

  private async exportData(format: ExportFormat, includePrivateNotes: boolean): Promise<ExportSummary> {
    if (format === "markdown") {
      const { name, summary, file } = await this.core<{ name: string; summary: ExportSummary; file: Blob }>(
        "export_markdown", { includePrivateNotes },
      );
      save(file, name);
      return { ...summary, destination: name };
    }
    const name = await this.core<string>("export_name");
    const file = await (await online("GET", this.db(`export.json${includePrivateNotes ? "?private=true" : ""}`))).blob();
    const kept = JSON.parse(await file.text()) as Record<string, Record<string, unknown>[] | undefined>;
    save(file, name);
    const count = (table: string) => kept[table]?.length ?? 0;
    return {
      destination: name, format, lists: count("lists"), tasks: count("tasks"), noteFolders: count("note_folders"),
      notes: count("notes"), noteLinks: count("note_links"),
      privateNotes: kept.notes?.filter((note) => note.exclude_from_ai).length ?? 0,
    };
  }
}

const site = new Site();

export const platform: Transport = {
  call: <T>(command: string, args?: InvokeArgs, options?: InvokeOptions) =>
    site.call(command, args as Record<string, unknown> | undefined, options) as Promise<T>,
  listen: (event, handler) => site.listen(event, handler),
  capabilities: {
    pomodoro: false, sound: false, menuBar: false, quickCapture: false, windowPlacement: false, website: true,
  },
};
