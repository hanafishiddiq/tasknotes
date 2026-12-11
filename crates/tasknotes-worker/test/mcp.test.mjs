// The remote MCP at `/mcp` in `wrangler dev` (batch 6, Ticket 02; ADR 0018):
// only an Agent Key opens it, its tools are the local server's, a change
// reaches the feed and the audit names the key, and Exclude from AI holds
// exactly as in the local server's privacy tests (`tasknotes-mcp/tests/
// privacy.rs`), ported here. The protocol's own rules are tested natively
// (`tasknotes-mcp/tests/remote.rs`). Synthetic people and data only.
import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { world } from "./world.mjs";

const { base, people, signIn, withSession, json, myId } = world(8797);

const SECRET = "secret-marker-5512";
const PRIVATE_TITLE = "Private synthetic journal";
const NEVER = "00000000-0000-4000-8000-00000000beef";
const NEVER_LINK = "00000000-0000-4000-8000-00000000cafe";
const ACCEPT = "application/json, text/event-stream";

/** The operator, signed in on the website, with an Agent Key. */
async function account(name = `Synthetic agent ${randomUUID().slice(0, 8)}`) {
  const session = (await signIn(people.operator)).session;
  const id = await myId(session);
  const person = withSession(session, { Origin: base });
  const created = await json("/v1/keys", { method: "POST", headers: person, body: { name } });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  return { id, person, key: created.json.secret, keyId: created.json.key.id };
}

/** One JSON-RPC request to `/mcp`, as a client before 2026-07-28 sends it. */
async function rpc(key, method, params = {}, headers = {}) {
  const response = await fetch(`${base}/mcp`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${key}`,
      Accept: ACCEPT,
      "Content-Type": "application/json",
      "MCP-Protocol-Version": "2025-06-18",
      ...headers,
    },
    body: JSON.stringify({ jsonrpc: "2.0", id: randomUUID(), method, params }),
  });
  const text = await response.text();
  return { status: response.status, headers: response.headers, body: text ? JSON.parse(text) : null };
}

/** A tool's envelope, checked as the local tests check it. */
async function call(key, tool, args = {}) {
  const { status, body } = await rpc(key, "tools/call", { name: tool, arguments: args });
  assert.equal(status, 200, JSON.stringify(body));
  const result = body.result;
  assert.ok(result, `${tool}: ${JSON.stringify(body)}`);
  const envelope = result.structuredContent;
  assert.equal(envelope.schema_version, 1);
  assert.deepEqual(JSON.parse(result.content[0].text), envelope);
  assert.equal(result.isError, envelope.ok === false);
  return envelope;
}

/** A command from the person's own website session, which has read
 * everything up to now. */
async function command(person, id, name, args) {
  const answer = await json(`/v1/db/${id}/commands`, {
    method: "POST",
    headers: person,
    body: { command: name, args, read_revision: await lastSeq(person, id), client_change_id: randomUUID() },
  });
  assert.equal(answer.json.ok, true, `${name}: ${JSON.stringify(answer.json)}`);
  return answer.json.result;
}

async function lastSeq(person, id) {
  return (await json(`/v1/db/${id}/rows`, { headers: person })).json.last_seq;
}

test("an Agent Key opens the local server's tools, its change is fed and audited under its name", async () => {
  const { id, person, key } = await account("Claude on the phone");
  const hello = await rpc(key, "initialize", {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "synthetic-client", version: "1" },
  });
  assert.equal(hello.status, 200);
  assert.equal(hello.body.result.protocolVersion, "2025-06-18");
  assert.equal(hello.body.result.serverInfo.name, "tasknotes");
  assert.equal(hello.headers.get("mcp-session-id"), null, "stateless: no session");
  const initialized = await fetch(`${base}/mcp`, {
    method: "POST",
    headers: { Authorization: `Bearer ${key}`, Accept: ACCEPT, "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }),
  });
  assert.equal(initialized.status, 202);

  const tools = (await rpc(key, "tools/list")).body.result.tools.map((tool) => tool.name);
  for (const name of ["task_create", "task_list", "note_get", "bulk_preview", "audit_list"]) {
    assert.ok(tools.includes(name), name);
  }
  assert.ok(!tools.some((name) => name.includes("exclude") || name.includes("privacy")));

  const before = await lastSeq(person, id);
  const made = await call(key, "task_create", { title: "Synthetic from the phone" });
  assert.equal(made.ok, true, JSON.stringify(made));
  // Every copy hears of it: the feed moved.
  assert.equal(await lastSeq(person, id), before + 1);
  // Reads move nothing.
  await call(key, "task_list");
  assert.equal(await lastSeq(person, id), before + 1);

  const audit = await json(`/v1/db/${id}/rows?table=audit_entries&limit=500`, { headers: person });
  const entry = audit.json.rows
    .map((r) => r.row)
    .findLast((row) => row.action === "task.create" && row.entity_id === made.item.id);
  assert.deepEqual([entry.interface, entry.agent_key, entry.account_id], ["mcp", "Claude on the phone", id]);
  // `/mcp` is always the interface mcp, whatever the client claims.
  const claimed = await rpc(key, "tools/call", { name: "task_create", arguments: { title: "Synthetic claiming cli" } }, { "X-Tasknotes-Interface": "cli" });
  const claimedId = claimed.body.result.structuredContent.item.id;
  const claimedAudit = await json(`/v1/db/${id}/rows?table=audit_entries&limit=500`, { headers: person });
  const claimedEntry = claimedAudit.json.rows.map((r) => r.row).findLast((row) => row.entity_id === claimedId);
  assert.equal(claimedEntry.interface, "mcp");

  // A 2026-07-28 client names its version on every request.
  const discovered = await fetch(`${base}/mcp`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${key}`,
      Accept: ACCEPT,
      "Content-Type": "application/json",
      "MCP-Protocol-Version": "2026-07-28",
      "Mcp-Method": "server/discover",
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "server/discover",
      params: {
        _meta: {
          "io.modelcontextprotocol/protocolVersion": "2026-07-28",
          "io.modelcontextprotocol/clientCapabilities": {},
        },
      },
    }),
  });
  assert.equal(discovered.status, 200);
  const result = (await discovered.json()).result;
  assert.equal(result.resultType, "complete");
  assert.ok(result.supportedVersions.includes("2026-07-28"));
});

test("only a working Agent Key opens /mcp, and only from no browser or Tasknotes itself", async () => {
  const { id, person, key, keyId } = await account();
  const list = (headers) =>
    fetch(`${base}/mcp`, {
      method: "POST",
      headers: { Accept: ACCEPT, "Content-Type": "application/json", ...headers },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
    });
  const none = await list({});
  assert.equal(none.status, 401);
  assert.match(none.headers.get("www-authenticate"), /^Bearer/);
  // The person's own sessions are not keys.
  assert.equal((await list(person)).status, 401);
  assert.equal((await list({ Authorization: `Bearer tns_${"0".repeat(64)}` })).status, 401);
  assert.equal((await list({ Authorization: `Bearer tnk_${"0".repeat(64)}` })).status, 401);
  // A page on another site may not use it, even with the key.
  assert.equal((await list({ Authorization: `Bearer ${key}`, Origin: "https://elsewhere.example.test" })).status, 403);
  assert.equal((await list({ Authorization: `Bearer ${key}`, Origin: base })).status, 200);
  // No stream and no session to end.
  for (const method of ["GET", "DELETE"]) {
    const response = await fetch(`${base}/mcp`, { method, headers: { Authorization: `Bearer ${key}` } });
    assert.equal(response.status, 405, method);
  }
  // `/mcp` is the only door.
  const side = await fetch(`${base}/v1/db/${id}/mcp`, {
    method: "POST",
    headers: { Authorization: `Bearer ${key}`, Accept: ACCEPT, "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
  });
  assert.equal(side.status, 404);
  // Revoked: refused at once.
  assert.equal((await json(`/v1/keys/${keyId}`, { method: "DELETE", headers: person })).status, 200);
  assert.equal((await list({ Authorization: `Bearer ${key}` })).status, 401);
});

test("after a Restore, the key's next call is told to read again", async () => {
  const { id, person, key } = await account();
  const made = await call(key, "task_create", { title: "Synthetic before" });
  const snapshot = await json(`/v1/db/${id}/snapshots`, { method: "POST", headers: person });
  assert.equal(snapshot.status, 201, JSON.stringify(snapshot.json));
  const restored = await json(`/v1/db/${id}/snapshots/${snapshot.json.id}/restore`, { method: "POST", headers: person });
  assert.equal(restored.status, 200, JSON.stringify(restored.json));
  const told = await call(key, "task_get", { id: made.item.id });
  assert.equal(told.error?.code, "database_restored", JSON.stringify(told));
  const again = await call(key, "task_get", { id: made.item.id });
  assert.equal(again.ok, true, JSON.stringify(again));
});

// --- Exclude from AI, ported from tasknotes-mcp/tests/privacy.rs ----------

// One Account holds every test's data (the Sign-up Limit is 1), so the
// private world is built once; the tests below only read, or are refused.
let built;
const privateWorld = async () => (built ??= await buildPrivateWorld());

async function buildPrivateWorld() {
  const { id, person, key } = await account();
  const task = await command(person, id, "create_task", { title: "Synthetic weekly review", description: "" });
  const vault = await command(person, id, "create_note_folder", { name: "Vault", parentId: null });
  const put = (markdown, folderId = null) => command(person, id, "create_note", { markdown, folderId });
  const shared = await put("# Shared synthetic plan\n\nGarden layout");
  const priv = await put(`# ${PRIVATE_TITLE}\n\n${SECRET} garden layout`, vault.id);
  let removed = await put(`# Removed journal\n\n${SECRET} two`);
  await command(person, id, "link_note", { taskId: task.id, noteId: shared.id });
  const privateLink = await command(person, id, "link_note", { taskId: task.id, noteId: priv.id });
  removed = await command(person, id, "set_note_removed", { id: removed.id, expectedRevision: 1, removed: true });
  for (const note of [priv, removed]) {
    await command(person, id, "set_note_exclude_from_ai", { id: note.id, excludeFromAi: true });
  }
  const leaks = [SECRET, PRIVATE_TITLE, priv.id, removed.id, privateLink.id];
  /** Call, and prove nothing about the private Notes came back. */
  const safe = async (tool, args) => {
    const envelope = await call(key, tool, args);
    const out = JSON.stringify(envelope);
    for (const leak of leaks) assert.ok(!out.includes(leak), `${tool} ${JSON.stringify(args)} leaked ${leak}: ${out}`);
    return envelope;
  };
  return { id, person, key, task, vault, shared, priv, removed, privateLink, safe };
}

const masked = (envelope, id) => JSON.stringify(envelope).replaceAll(id, "<ID>");

test("every tool naming an excluded Note answers as for an unused id", async () => {
  const w = await privateWorld();
  const calls = [
    ["note_get", (id) => ({ id })],
    ["note_update", (id) => ({ id, revision: 1, markdown: "# AI text" })],
    ["note_move", (id) => ({ id, revision: 1, no_folder: true })],
    ["note_remove", (id) => ({ id, revision: 1 })],
    ["note_restore", (id) => ({ id, revision: 2 })],
    ["note_tasks", (id) => ({ id })],
    ["audit_list", (id) => ({ entity_id: id })],
    ["link_create", (id) => ({ task_id: w.task.id, note_id: id })],
  ];
  for (const note of [w.priv.id, w.removed.id]) {
    for (const [tool, args] of calls) {
      const priv = await w.safe(tool, args(note));
      const never = await w.safe(tool, args(NEVER));
      assert.equal(masked(priv, note), masked(never, NEVER), tool);
    }
  }
  for (const tool of ["link_get", "link_remove", "link_restore", "audit_list"]) {
    const keyName = tool === "audit_list" ? "entity_id" : "id";
    const priv = await w.safe(tool, { [keyName]: w.privateLink.id });
    const never = await w.safe(tool, { [keyName]: NEVER_LINK });
    assert.equal(masked(priv, w.privateLink.id), masked(never, NEVER_LINK), tool);
  }
  // Refused attempts changed nothing the person can see.
  const notes = await json(`/v1/db/${w.id}/rows?table=notes&limit=500`, { headers: w.person });
  const note = notes.json.rows.map((r) => r.row).find((row) => row.id === w.priv.id);
  assert.ok(note.markdown.includes(SECRET));
  assert.equal(note.revision, w.priv.revision);
});

test("listings, searches, counts and links leave excluded Notes out", async () => {
  const w = await privateWorld();
  const notes = await w.safe("note_list", {});
  assert.deepEqual(notes.items.map((n) => n.id), [w.shared.id]);
  assert.equal((await w.safe("note_list", { text: "garden" })).items.length, 1);
  assert.deepEqual((await w.safe("note_list", { text: SECRET })).items, []);
  assert.deepEqual((await w.safe("note_list", { folder_id: w.vault.id })).items, []);
  assert.equal((await w.safe("folder_get", { id: w.vault.id })).item.note_count, 0);
  assert.equal((await w.safe("folder_list", {})).items[0].note_count, 0);
  const linked = await w.safe("task_notes", { id: w.task.id });
  assert.deepEqual(linked.items.map((l) => l.note_id), [w.shared.id]);
  assert.deepEqual((await w.safe("removed_list", {})).items, []);
  assert.deepEqual((await w.safe("removed_list", { text: SECRET })).items, []);
  assert.ok((await w.safe("audit_list", { limit: 100 })).items.length > 0);
  await w.safe("task_list", { text: SECRET });
  await w.safe("task_get", { id: w.task.id });
});

test("an AI cannot change the exclude flag or see it", async () => {
  const w = await privateWorld();
  const shared = await w.safe("note_get", { id: w.shared.id });
  assert.equal(shared.item.exclude_from_ai, undefined);
  const refused = await w.safe("note_update", {
    id: w.shared.id,
    revision: 1,
    markdown: "# x",
    exclude_from_ai: false,
  });
  assert.equal(refused.error.code, "invalid_input");
  assert.ok(refused.error.message.includes("exclude_from_ai"));
});
