// The Worker API in `wrangler dev` (Miniflare, local only): commands,
// paged rows, the feed WebSocket, images in R2, the export and Snapshots
// (batch 6, Ticket 01). Each test uses a
// fresh database. Synthetic data only; nothing is deployed.
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomBytes, randomUUID } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const port = 8798;
const base = `http://127.0.0.1:${port}`;
const token = randomBytes(32).toString("hex");
const state = mkdtempSync(join(tmpdir(), "tasknotes-worker-"));
let dev;
let log = "";

before(async () => {
  writeFileSync(".dev.vars", `TASKNOTES_DEV_TOKEN=${token}\nWRITE_LIMIT=1000000\nAI_LIMIT=1000000\n`, { mode: 0o600 });
  dev = spawn(
    "npx",
    ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1", "--persist-to", state],
    {
      detached: true,
      stdio: ["ignore", "pipe", "pipe"],
      // The probe route that panics on purpose, and the dev token that
      // reaches a fresh database per test, exist only in this build.
      env: { ...process.env, TASKNOTES_WORKER_BUILD_FLAGS: "--features panic-probe,dev-token" },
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
  stopDev(dev);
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
  assert.equal((await call(`/nowhere`)).status, 404);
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

// ---- Images in R2, the export and Snapshots (ADR 0020) ----

const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);

async function upload(db, task, id, change, bytes = PNG, type = "image/png", as) {
  const q = new URLSearchParams({ task, id, client_change_id: change, read_revision: String(lastSeq.get(db) ?? 0) });
  const response = await fetch(`${base}/v1/db/${db}/images?${q}`, {
    method: "POST",
    headers: headers(as, { "Content-Type": type }),
    body: bytes,
  });
  const json = await response.json();
  if (json?.seq) lastSeq.set(db, Math.max(lastSeq.get(db) ?? 0, json.seq));
  return { status: response.status, json };
}

async function bytesOf(db, id, as) {
  const response = await fetch(`${base}/v1/db/${db}/images/${id}`, { headers: headers(as) });
  return { status: response.status, type: response.headers.get("Content-Type"), response };
}

const snapshotsOf = async (db) => (await call(`/v1/db/${db}/snapshots`)).json.snapshots;

test("an image's bytes are kept in R2 and recorded once, under the ADR 0012 rules", async () => {
  const db = newDb();
  const task = await newTask(db, "Synthetic with a picture", "c-1");
  const id = randomUUID();
  const added = await upload(db, task.id, id, "c-2");
  assert.equal(added.status, 200, JSON.stringify(added.json));
  assert.equal(added.json.ok, true, JSON.stringify(added.json));
  assert.equal(added.json.result.size, PNG.length);
  assert.match(added.json.result.sha256, /^[0-9a-f]{64}$/);

  const read = await bytesOf(db, id);
  assert.equal(read.status, 200);
  assert.equal(read.type, "image/png");
  assert.equal(read.response.headers.get("X-Content-Type-Options"), "nosniff");
  assert.deepEqual(Buffer.from(await read.response.arrayBuffer()), PNG);
  assert.equal((await bytesOf(db, id, "mcp")).status, 403);

  // The feed carries the description, never the bytes.
  const rows = await call(`/v1/db/${db}/rows?table=task_images`);
  assert.equal(rows.json.rows.length, 1);
  assert.equal(rows.json.rows[0].row.bytes, undefined);

  // A repeat is answered from the first result, whatever id it names; the
  // other id's bytes are not kept.
  const other = randomUUID();
  const again = await upload(db, task.id, other, "c-2");
  assert.deepEqual([again.json.replayed, again.json.result.id], [true, id]);
  assert.equal((await bytesOf(db, other)).status, 404);

  // Refused: an SVG, a file too large, a Removed Task, and no Task at all.
  const svg = await upload(db, task.id, randomUUID(), "c-3", Buffer.from("<svg/>"), "image/svg+xml");
  assert.equal(svg.status, 400);
  const big = Buffer.concat([PNG, Buffer.alloc(10 * 1024 * 1024)]);
  assert.equal((await upload(db, task.id, randomUUID(), "c-4", big)).status, 400);
  const removed = await send(db, "set_task_removed", { id: task.id, expectedRevision: task.revision, removed: true }, "c-5");
  assert.equal(removed.json.ok, true, JSON.stringify(removed.json));
  const late = randomUUID();
  const refused = await upload(db, task.id, late, "c-6");
  assert.deepEqual([refused.json.ok, refused.json.error.code], [false, "removed"]);
  assert.equal((await bytesOf(db, late)).status, 404);
});

test("the export embeds every image's bytes from R2", async () => {
  const db = newDb();
  const task = await newTask(db, "Synthetic exported", "c-1");
  await upload(db, task.id, randomUUID(), "c-2");
  const response = await fetch(`${base}/v1/db/${db}/export.json`, { headers: headers() });
  assert.equal(response.status, 200);
  const text = await response.text();
  assert.ok(text.includes(PNG.toString("base64").slice(0, 16)), "the bytes, in base64");
  assert.ok(text.includes("Synthetic exported"));
  const ai = await fetch(`${base}/v1/db/${db}/export.json?private=true`, { headers: headers("mcp") });
  assert.equal(ai.status, 403);
});

test("a Daily Snapshot is taken before the day's first change, once", async () => {
  const db = newDb();
  await newTask(db, "Synthetic first", "c-1");
  await newTask(db, "Synthetic second", "c-2");
  const taken = await snapshotsOf(db);
  assert.deepEqual(taken.map((s) => s.kind), ["daily"]);
  // Taken before the first change: the day's starting point.
  const daily = await call(`/v1/db/${db}/snapshots/${taken[0].id}`);
  const tasks = daily.json.tables.find((t) => t.name === "tasks");
  assert.equal(tasks.rows.length, 0);
});

test("a Restore keeps a Pre-restore Snapshot, brings the rows back and makes every copy rebuild", async () => {
  const db = newDb();
  const task = await newTask(db, "Synthetic original", "c-1");
  const manual = await call(`/v1/db/${db}/snapshots`, { method: "POST" });
  assert.equal(manual.status, 201);
  assert.equal(manual.json.kind, "manual");
  const renamed = await send(
    db,
    "update_task",
    { id: task.id, title: "Synthetic renamed", description: "", expectedRevision: task.revision },
    "c-2",
  );
  assert.equal(renamed.json.ok, true, JSON.stringify(renamed.json));
  const feed = openFeed(db, lastSeq.get(db));
  await feed.until((m) => m.some((x) => x.type === "caught_up"), "caught_up");

  for (const as of ["mcp"]) {
    const refused = await call(`/v1/db/${db}/snapshots/${manual.json.id}/restore`, { method: "POST", as });
    assert.deepEqual([refused.status, refused.json.error.code], [403, "desktop_only"]);
    assert.equal((await call(`/v1/db/${db}/snapshots`, { as })).status, 403);
  }
  const missing = `${manual.json.id.slice(0, 26)}00000000-0000-4000-8000-000000000000`;
  assert.equal((await call(`/v1/db/${db}/snapshots/${missing}/restore`, { method: "POST" })).status, 404);

  const restored = await call(`/v1/db/${db}/snapshots/${manual.json.id}/restore`, { method: "POST" });
  assert.equal(restored.status, 200, JSON.stringify(restored.json));
  assert.equal(restored.json.pre_restore.kind, "pre_restore");
  await feed.until((m) => m.some((x) => x.type === "resync"), "resync");

  const rows = await call(`/v1/db/${db}/rows?table=tasks`);
  assert.equal(rows.json.rows[0].row.title, "Synthetic original");
  assert.ok(rows.json.rows[0].row.revision > renamed.json.result.revision, "a new revision");
  const audit = await call(`/v1/db/${db}/rows?table=audit_entries`);
  assert.ok(audit.json.rows.some((r) => r.row.action === "backup.restore" && r.row.entity_id === manual.json.id));
  assert.ok(audit.json.rows.some((r) => r.row.action === "task.update"), "entries since are kept");
  // A change read before the Restore is refused.
  const stale = await send(db, "create_task", { title: "Synthetic late", description: "" }, "c-3");
  assert.equal(stale.json?.error?.code ?? stale.json?.ok, "database_restored");
  const kinds = (await snapshotsOf(db)).map((s) => s.kind).sort();
  assert.deepEqual(kinds, ["daily", "manual", "pre_restore"]);
  // The Pre-restore Snapshot holds the renamed Task: restoring it undoes the Restore.
  const pre = await call(`/v1/db/${db}/snapshots/${restored.json.pre_restore.id}`);
  assert.equal(pre.json.tables.find((t) => t.name === "tasks").rows[0].title, "Synthetic renamed");
});

test("a Snapshot made on a file loads into an empty Account byte for byte", async () => {
  const made = JSON.parse(
    execFileSync(
      "cargo",
      ["run", "-q", "--manifest-path", "../tasknotes-core/Cargo.toml", "--example", "synthetic_snapshot"],
      { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
    ),
  );
  const db = newDb();
  const imported = await call(`/v1/db/${db}/import`, { method: "POST", body: made.snapshot });
  assert.equal(imported.status, 200, JSON.stringify(imported.json));
  const [imageId] = imported.json.images;
  assert.deepEqual(imported.json.images, Object.keys(made.images));

  // Only the image's own bytes are taken for it.
  const put = (body) =>
    fetch(`${base}/v1/db/${db}/images/${imageId}`, { method: "PUT", headers: headers(), body });
  assert.equal((await put(Buffer.concat([PNG, Buffer.from([1])]))).status, 400);
  assert.equal((await put(Buffer.from(made.images[imageId]))).status, 204);
  const read = await bytesOf(db, imageId);
  assert.deepEqual(Buffer.from(await read.response.arrayBuffer()), Buffer.from(made.images[imageId]));

  // Taken again inside the Durable Object: the same rows, to the byte.
  const manual = await call(`/v1/db/${db}/snapshots`, { method: "POST" });
  const copy = await call(`/v1/db/${db}/snapshots/${manual.json.id}`);
  assert.deepEqual(copy.json.tables, made.snapshot.tables);
  assert.deepEqual(copy.json.images, made.snapshot.images);
  assert.equal(JSON.stringify(copy.json.tables), JSON.stringify(made.snapshot.tables));

  // Only into an empty Account, and only from the person's own devices.
  const again = await call(`/v1/db/${db}/import`, { method: "POST", body: made.snapshot });
  assert.deepEqual([again.status, again.json.error.code], [409, "account_not_empty"]);
  assert.equal((await call(`/v1/db/${newDb()}/import`, { method: "POST", body: made.snapshot, as: "mcp" })).status, 403);
  const broken = await call(`/v1/db/${newDb()}/import`, { method: "POST", body: { format: "other" } });
  assert.deepEqual([broken.status, broken.json.error.code], [400, "snapshot_not_usable"]);
});

/** Puts `body` into the local bucket of this `wrangler dev`, as a Snapshot
 * an older Worker stored; never the real bucket (`--local`). */
function storeInLocalBucket(key, body) {
  const file = join(state, "upload.json");
  writeFileSync(file, body);
  execFileSync(
    "npx",
    ["wrangler", "r2", "object", "put", `tasknotes-files/${key}`, "--file", file, "--local", "--persist-to", state],
    { stdio: "pipe" },
  );
  rmSync(file);
}

const V33 = readFileSync("../tasknotes-core/tests/fixtures/snapshot-v33.json", "utf8");

test("a Snapshot taken under the previous schema imports and restores through the migrations", async () => {
  const { snapshot: old, images } = JSON.parse(V33);
  assert.equal(old.schema_version, 33);
  const db = newDb();
  const imported = await call(`/v1/db/${db}/import`, { method: "POST", body: old });
  assert.equal(imported.status, 200, JSON.stringify(imported.json));
  for (const [id, bytes] of Object.entries(images)) {
    const put = await fetch(`${base}/v1/db/${db}/images/${id}`, { method: "PUT", headers: headers(), body: Buffer.from(bytes) });
    assert.equal(put.status, 204);
  }
  // Every row arrives; v34 gave Audit Entries an empty Agent Key, and v35
  // a table of field clocks, empty until the next edit.
  const manual = await call(`/v1/db/${db}/snapshots`, { method: "POST" });
  const copy = (await call(`/v1/db/${db}/snapshots/${manual.json.id}`)).json;
  assert.ok(copy.schema_version > old.schema_version);
  assert.deepEqual(copy.tables.map((t) => t.name), [...old.tables.map((t) => t.name), "field_clocks"]);
  assert.deepEqual(copy.tables.at(-1).rows, []);
  for (const [at, table] of old.tables.entries()) {
    const expected = table.name === "audit_entries" ? table.rows.map((r) => ({ ...r, agent_key: null })) : table.rows;
    assert.deepEqual(copy.tables[at].rows, expected, table.name);
  }

  // A change after it, then the v33 Snapshot itself, as an older Worker kept it.
  const shelf = (await call(`/v1/db/${db}/rows?table=tasks`)).json.rows.map((r) => r.row).find((t) => t.title === "Synthetic shelf");
  // Read after the import, which every copy rebuilds from.
  lastSeq.set(db, (await call(`/v1/db/${db}/rows`)).json.last_seq);
  const renamed = await send(
    db,
    "update_task",
    { id: shelf.id, title: "Synthetic renamed", description: shelf.description, expectedRevision: shelf.revision },
    "c-1",
  );
  assert.equal(renamed.json.ok, true, JSON.stringify(renamed.json));
  const kept = `${String(old.taken_at).padStart(13, "0")}-manual-${randomUUID()}`;
  storeInLocalBucket(`accounts/${db}/snapshots/${kept}.json`, JSON.stringify(old));

  // Listed with every Snapshot's size.
  const listed = await snapshotsOf(db);
  assert.ok(listed.every((s) => Number.isInteger(s.sizeBytes) && s.sizeBytes > 0), JSON.stringify(listed));
  assert.equal(listed.find((s) => s.id === kept).sizeBytes, Buffer.byteLength(JSON.stringify(old)));

  const restored = await call(`/v1/db/${db}/snapshots/${kept}/restore`, { method: "POST" });
  assert.equal(restored.status, 200, JSON.stringify(restored.json));
  assert.equal(restored.json.pre_restore.kind, "pre_restore");
  // The answer already carries the size it was stored with.
  const listedPre = (await snapshotsOf(db)).find((s) => s.id === restored.json.pre_restore.id);
  assert.equal(restored.json.pre_restore.sizeBytes, listedPre.sizeBytes);
  const back = (await call(`/v1/db/${db}/rows?table=tasks`)).json.rows.map((r) => r.row).find((t) => t.id === shelf.id);
  assert.equal(back.title, "Synthetic shelf");
  assert.ok(back.revision > renamed.json.result.revision, "a new revision");
  const audit = (await call(`/v1/db/${db}/rows?table=audit_entries`)).json.rows.map((r) => r.row);
  assert.ok(audit.some((r) => r.action === "backup.restore" && r.entity_id === kept));
  assert.ok(audit.some((r) => r.action === "task.update" && r.entity_id === shelf.id), "entries since are kept");
  // Again: each one is brought forward afresh.
  const twice = await call(`/v1/db/${db}/snapshots/${kept}/restore`, { method: "POST" });
  assert.equal(twice.status, 200, JSON.stringify(twice.json));

  // One that does not fit its schema is refused before a Pre-restore Snapshot is kept.
  const misfit = JSON.parse(V33).snapshot;
  misfit.tables.find((t) => t.name === "tasks").rows[0].not_a_column = 1;
  const bad = `${String(old.taken_at).padStart(13, "0")}-manual-${randomUUID()}`;
  storeInLocalBucket(`accounts/${db}/snapshots/${bad}.json`, JSON.stringify(misfit));
  const before = (await snapshotsOf(db)).length;
  const refused = await call(`/v1/db/${db}/snapshots/${bad}/restore`, { method: "POST" });
  assert.deepEqual([refused.status, refused.json.error.code], [400, "snapshot_not_usable"]);
  assert.equal((await snapshotsOf(db)).length, before);
  const unknown = await call(`/v1/db/${newDb()}/import`, { method: "POST", body: { ...old, schema_version: 32 } });
  assert.deepEqual([unknown.status, unknown.json.error.code], [400, "snapshot_not_usable"]);
});

test("the website is the person's own window, and every Audit Entry names the Account", async () => {
  const db = newDb();
  const made = await send(db, "create_task", { title: "Synthetic from the browser", description: "" }, "c-1", "web");
  assert.equal(made.json.ok, true, JSON.stringify(made.json));
  const rows = await call(`/v1/db/${db}/rows?table=audit_entries`, { as: "web" });
  assert.equal(rows.status, 200);
  const [entry] = rows.json.rows.map((r) => r.row);
  assert.deepEqual([entry.interface, entry.account_id, entry.action], ["web", db, "task.create"]);
  await send(db, "create_task", { title: "Synthetic by an agent", description: "" }, "c-2", "mcp");
  const all = await call(`/v1/db/${db}/rows?table=audit_entries`);
  assert.deepEqual(
    all.json.rows.map((r) => [r.row.interface, r.row.account_id]).sort(),
    [["mcp", db], ["web", db]],
  );
  assert.equal((await call(`/v1/db/${db}/snapshots`, { as: "web" })).status, 200);
});

/** Stops `wrangler dev` and everything it started (npx, wrangler, workerd):
 * signalling npx alone leaves them running on Linux, and the open pipes
 * then keep this process alive. */
function stopDev(child) {
  if (!child) return;
  try {
    process.kill(-child.pid, "SIGTERM");
  } catch {
    // Already gone.
  }
  child.stdout?.destroy();
  child.stderr?.destroy();
  child.unref();
}
