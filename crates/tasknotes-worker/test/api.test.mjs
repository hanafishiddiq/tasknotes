// The Worker API in `wrangler dev` (Miniflare, local only): commands,
// paged rows and the feed WebSocket (batch 6, Ticket 01). Each test uses a
// fresh database. Synthetic data only; nothing is deployed.
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const port = 8798;
const base = `http://127.0.0.1:${port}`;
const token = randomBytes(32).toString("hex");
const state = mkdtempSync(join(tmpdir(), "tasknotes-worker-"));
let dev;
let log = "";

before(async () => {
  writeFileSync(".dev.vars", `TASKNOTES_DEV_TOKEN=${token}\n`, { mode: 0o600 });
  dev = spawn(
    "npx",
    ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1", "--persist-to", state],
    {
      stdio: ["ignore", "pipe", "pipe"],
      // The probe route that panics on purpose exists only in this build.
      env: { ...process.env, TASKNOTES_WORKER_BUILD_FLAGS: "--features panic-probe" },
    },
  );
  dev.stdout.on("data", (d) => (log += d));
  dev.stderr.on("data", (d) => (log += d));
  for (let i = 0; i < 600 && !log.includes("Ready on"); i++) {
    if (dev.exitCode !== null) throw new Error(`wrangler dev exited:\n${log}`);
    await new Promise((r) => setTimeout(r, 500));
  }
  if (!log.includes("Ready on")) throw new Error(`wrangler dev did not start:\n${log}`);
});

after(() => {
  dev?.kill("SIGINT");
  rmSync(".dev.vars", { force: true });
  rmSync(state, { recursive: true, force: true });
});

let fresh = 0;
const newDb = () => `test-${Date.now()}-${fresh++}`;

function headers(interfaceName, extra = {}) {
  const h = { Authorization: `Bearer ${token}`, ...extra };
  if (interfaceName) h["X-Tasknotes-Interface"] = interfaceName;
  return h;
}

async function call(path, { method = "GET", body, as, auth = true } = {}) {
  const response = await fetch(`${base}${path}`, {
    method,
    headers: auth ? headers(as, body ? { "Content-Type": "application/json" } : {}) : {},
    body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body),
  });
  const text = await response.text();
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

let lastSeq = new Map();
async function send(db, command, args, id, as) {
  const read = lastSeq.get(db) ?? 0;
  const res = await call(`/v1/db/${db}/commands`, {
    method: "POST",
    as,
    body: { command, args, read_revision: read, client_change_id: id },
  });
  if (res.json?.seq) lastSeq.set(db, Math.max(read, res.json.seq));
  return res;
}

async function newTask(db, title, id) {
  const res = await send(db, "create_task", { title, description: "" }, id);
  assert.equal(res.status, 200, JSON.stringify(res.json));
  assert.equal(res.json.ok, true);
  return res.json.result;
}

/** Opens the feed and collects its messages. */
function openFeed(db, afterSeq, as) {
  const messages = [];
  const waiters = [];
  const extra = as ? { "X-Tasknotes-Interface": as } : {};
  const socket = new WebSocket(`ws://127.0.0.1:${port}/v1/db/${db}/feed?after=${afterSeq}`, {
    headers: { Authorization: `Bearer ${token}`, ...extra },
  });
  const settle = () => {
    for (const w of waiters.splice(0)) w();
  };
  socket.addEventListener("message", (event) => {
    messages.push(JSON.parse(event.data));
    settle();
  });
  socket.addEventListener("close", settle);
  socket.addEventListener("error", settle);
  return {
    socket,
    messages,
    async until(check, what) {
      const deadline = Date.now() + 10_000;
      while (!check(messages)) {
        if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}: ${JSON.stringify(messages)}`);
        await new Promise((r) => {
          waiters.push(r);
          setTimeout(r, 200);
        });
      }
    },
  };
}

const entrySeqs = (messages) => messages.filter((m) => m.type === "entry").map((m) => m.seq);

test("signing in is required, and only known addresses answer", async () => {
  const db = newDb();
  assert.equal((await call(`/v1/db/${db}/rows`, { auth: false })).status, 401);
  const wrong = await fetch(`${base}/v1/db/${db}/rows`, { headers: { Authorization: "Bearer nope" } });
  assert.equal(wrong.status, 401);
  assert.equal((await call(`/v1/db/${db}/other`)).status, 404);
  assert.equal((await call(`/v1/db/bad.id/rows`)).status, 404);
  assert.equal((await call(`/`)).status, 404);
  const unknown = await call(`/v1/db/${db}/rows`, { as: "robot" });
  assert.equal(unknown.status, 400);
});

test("a command runs once, and a repeat is answered from the first result", async () => {
  const db = newDb();
  const first = await send(db, "create_task", { title: "Synthetic", description: "" }, "c-1");
  assert.equal(first.status, 200);
  assert.deepEqual([first.json.ok, first.json.seq, first.json.replayed], [true, 1, false]);
  const again = await send(db, "create_task", { title: "Synthetic", description: "" }, "c-1");
  assert.deepEqual([again.json.replayed, again.json.seq], [true, 1]);
  assert.deepEqual(again.json.result, first.json.result);
  const rows = await call(`/v1/db/${db}/rows?table=tasks`);
  assert.equal(rows.json.rows.length, 1);
});

test("a refusal by the core is an outcome, and a bad envelope changes nothing", async () => {
  const db = newDb();
  const task = await newTask(db, "Shared", "c-1");
  const stale = await send(db, "change_task", { id: task.id, expectedRevision: 99, progress: 10 }, "c-2", "mcp");
  assert.equal(stale.status, 200);
  assert.equal(stale.json.ok, false);
  assert.equal(stale.json.error.code, "revision_conflict");
  assert.equal(stale.json.seq, 2);

  const bad = await call(`/v1/db/${db}/commands`, { method: "POST", body: "{not json" });
  assert.deepEqual([bad.status, bad.json.error.code], [400, "invalid_input"]);
  const unknown = await send(db, "drop_everything", {}, "c-3");
  assert.deepEqual([unknown.status, unknown.json.error.code], [400, "invalid_input"]);
  const ahead = await call(`/v1/db/${db}/commands`, {
    method: "POST",
    body: { command: "create_task", args: { title: "x", description: "" }, read_revision: 99, client_change_id: "c-4" },
  });
  assert.deepEqual([ahead.status, ahead.json.error.code], [400, "invalid_input"]);
  const tables = await call(`/v1/db/${db}/rows`);
  assert.equal(tables.json.last_seq, 2);
});

test("a new copy reads every table in pages", async () => {
  const db = newDb();
  const ids = [];
  for (let i = 0; i < 5; i++) ids.push((await newTask(db, `Page ${i}`, `c-${i}`)).id);
  const listing = await call(`/v1/db/${db}/rows`);
  assert.equal(listing.status, 200);
  assert.ok(listing.json.tables.includes("tasks"));
  assert.equal(listing.json.last_seq, 5);

  const seen = [];
  let cursor = null;
  let pages = 0;
  do {
    const q = cursor ? `&after=${encodeURIComponent(JSON.stringify(cursor))}` : "";
    const page = await call(`/v1/db/${db}/rows?table=tasks&limit=2${q}`);
    assert.equal(page.status, 200, JSON.stringify(page.json));
    seen.push(...page.json.rows.map((r) => r.key[0]));
    cursor = page.json.next_after;
    pages++;
  } while (cursor);
  assert.equal(pages, 3);
  assert.deepEqual(seen, [...ids].sort());

  for (const [query, code] of [
    ["table=feed_state", "invalid_input"],
    ["table=tasks&after=nope", "invalid_cursor"],
    ["table=tasks&limit=0", "invalid_input"],
  ]) {
    const refused = await call(`/v1/db/${db}/rows?${query}`);
    assert.deepEqual([refused.status, refused.json.error.code], [400, code], query);
  }
});

test("rows and the feed are for the person's own devices only", async () => {
  const db = newDb();
  await newTask(db, "Private", "c-1");
  for (const as of ["mcp", "cli"]) {
    const rows = await call(`/v1/db/${db}/rows?table=notes`, { as });
    assert.deepEqual([rows.status, rows.json.error.code], [403, "desktop_only"]);
  }
  const feed = openFeed(db, 0, "mcp");
  await feed.until(() => feed.socket.readyState === WebSocket.CLOSED, "the refusal");
  assert.equal(entrySeqs(feed.messages).length, 0);
});

test("the feed sends what came before, then each new entry as it is applied", async () => {
  const db = newDb();
  const task = await newTask(db, "Watched", "c-1");
  await send(db, "change_task", { id: task.id, expectedRevision: task.revision, progress: 30 }, "c-2");

  const feed = openFeed(db, 0);
  await feed.until((m) => m.some((x) => x.type === "caught_up"), "caught_up");
  assert.deepEqual(entrySeqs(feed.messages), [1, 2]);
  const first = feed.messages[0];
  assert.equal(first.command, "create_task");
  assert.ok(first.rows.some((r) => r.table === "tasks" && r.row.title === "Watched"));

  // Live: a change by another interface arrives on the open socket.
  await newTask(db, "Live", "c-3");
  await feed.until((m) => entrySeqs(m).includes(3), "entry 3");
  // A repeated change sends nothing new.
  await newTask(db, "Live", "c-3");
  await send(db, "create_task", { title: "Next", description: "" }, "c-4", "mcp");
  await feed.until((m) => entrySeqs(m).includes(4), "entry 4");
  assert.deepEqual(entrySeqs(feed.messages), [1, 2, 3, 4]);
  feed.socket.close();
});

test("the feed resumes exactly after the sequence it is given", async () => {
  const db = newDb();
  for (let i = 0; i < 4; i++) await newTask(db, `T${i}`, `c-${i}`);
  const feed = openFeed(db, 2);
  await feed.until((m) => m.some((x) => x.type === "caught_up"), "caught_up");
  assert.deepEqual(entrySeqs(feed.messages), [3, 4]);
  assert.equal(feed.messages.at(-1).last_seq, 4);
  feed.socket.close();

  const current = openFeed(db, 4);
  await current.until((m) => m.some((x) => x.type === "caught_up"), "caught_up");
  assert.deepEqual(entrySeqs(current.messages), []);
  current.socket.close();

  const ahead = openFeed(db, 9);
  await ahead.until(() => ahead.socket.readyState === WebSocket.CLOSED, "the refusal");
  assert.equal(ahead.messages.length, 0);
});

test("two open sockets each get every new entry once", async () => {
  const db = newDb();
  const a = openFeed(db, 0);
  const b = openFeed(db, 0);
  await a.until((m) => m.some((x) => x.type === "caught_up"), "a caught_up");
  await b.until((m) => m.some((x) => x.type === "caught_up"), "b caught_up");
  for (let i = 0; i < 3; i++) await newTask(db, `Both ${i}`, `c-${i}`);
  await a.until((m) => entrySeqs(m).length === 3, "a's entries");
  await b.until((m) => entrySeqs(m).length === 3, "b's entries");
  assert.deepEqual(entrySeqs(a.messages), [1, 2, 3]);
  assert.deepEqual(entrySeqs(b.messages), [1, 2, 3]);
  a.socket.close();
  b.socket.close();
});

test("a panic answers 500 at once, saves nothing, and the next request runs", async () => {
  const db = newDb();
  await newTask(db, "Before", "c-1");
  const started = Date.now();
  const response = await fetch(`${base}/v1/db/${db}/panic`, {
    method: "POST",
    headers: headers(),
    signal: AbortSignal.timeout(10_000),
  });
  assert.equal(response.status, 500);
  assert.equal((await response.json()).error.code, "internal");
  assert.ok(Date.now() - started < 5_000, "answered at once");
  // The probe moved the feed on by 1000 before panicking: rolled back.
  const tables = await call(`/v1/db/${db}/rows`);
  assert.equal(tables.json.last_seq, 1);
  await newTask(db, "After", "c-2");
  const rows = await call(`/v1/db/${db}/rows?table=tasks`);
  assert.deepEqual(rows.json.rows.map((r) => r.row.title).sort(), ["After", "Before"]);
  await newTask(newDb(), "Elsewhere", "c-1");
});
