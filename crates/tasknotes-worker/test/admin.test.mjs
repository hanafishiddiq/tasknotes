// Admin, quotas, Account Deletion and the privacy page in `wrangler dev`
// (batch 6, Ticket 02; ADR 0017), against the fake Google in `world.mjs`.
// The Operator is a synthetic address given as a variable, as the real one
// is given as a secret at deploy. Synthetic people and data only.
import { test } from "node:test";
import assert from "node:assert/strict";
import { randomBytes, randomUUID } from "node:crypto";
import { world } from "./world.mjs";

const { base, people, signIn, withSession, json, myId, googleAnswers, callback, cookiesOf, sha256hex } = world(8798, {
  OPERATOR_EMAIL: "Operator@Example.test",
  OPERATOR_CONTACT: "privacy-desk@example.test",
});

const third = { sub: "100000000000000000003", email: "third@example.test", name: "Synthetic Third" };
const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);
const MARKERS = ["Synthetic secret title 7731", "secret-body-4410", "Hidden synthetic note 9902"];
// Fields only content has; Admin must never answer with one.
const CONTENT_FIELDS = ["title", "description", "markdown", "notes", "tasks", "lists", "items", "subtasks"];

let operator;
let second;
let secondId;
let secondKey;

/** Admin as `headers` sends it, JSON. */
async function admin(path, { method = "GET", headers = {}, body } = {}) {
  return json(`/admin/api${path}`, { method, headers, body });
}

/** A command from a website session that has read everything. */
async function command(person, id, name, args) {
  const rows = await json(`/v1/db/${id}/rows`, { headers: person });
  const answer = await fetch(`${base}/v1/db/${id}/commands`, {
    method: "POST",
    headers: { ...person, "Content-Type": "application/json" },
    body: JSON.stringify({ command: name, args, read_revision: rows.json.last_seq, client_change_id: randomUUID() }),
  });
  return { status: answer.status, json: await answer.json() };
}

/** Every key anywhere in `value`. */
function keysOf(value, into = new Set()) {
  if (Array.isArray(value)) value.forEach((v) => keysOf(v, into));
  else if (value && typeof value === "object") {
    for (const [key, inner] of Object.entries(value)) {
      into.add(key);
      keysOf(inner, into);
    }
  }
  return into;
}

function noContent(label, text) {
  for (const marker of MARKERS) assert.ok(!text.includes(marker), `${label} carries ${marker}`);
  try {
    const keys = keysOf(JSON.parse(text));
    for (const field of CONTENT_FIELDS) assert.ok(!keys.has(field), `${label} has a "${field}" field`);
  } catch (error) {
    if (!(error instanceof SyntaxError)) throw error;
  }
}

test("only the Operator's own website session opens Admin; anyone else finds nothing", async () => {
  const signedOut = await fetch(`${base}/admin`);
  assert.equal(signedOut.status, 401);
  assert.match(await signedOut.text(), /Continue with Google/);
  assert.equal((await admin("/overview")).status, 401);

  operator = withSession((await signIn(people.operator)).session, { Origin: base });
  // The Sign-up Limit starts at 1: the next person waits.
  assert.equal((await signIn(people.second)).session, undefined);

  const page = await fetch(`${base}/admin`, { headers: operator });
  assert.equal(page.status, 200);
  assert.match(page.headers.get("content-security-policy"), /script-src 'self'/);
  assert.equal(page.headers.get("cache-control"), "no-store");
  assert.match(await page.text(), /Tasknotes Admin/);
  assert.equal((await fetch(`${base}/admin/admin.js`, { headers: operator })).status, 200);

  // A change from another site is refused even with the Operator's cookie.
  const { Origin, ...noOrigin } = operator;
  assert.equal((await admin("/signup-limit", { method: "PUT", headers: noOrigin, body: { limit: 2 } })).status, 403);
  assert.equal((await admin("/signup-limit", { method: "PUT", headers: operator, body: { limit: 2 } })).status, 200);
  // Raising the limit lets the next sign-in through.
  second = withSession((await signIn(people.second)).session, { Origin: base });
  assert.ok(second.Cookie);
  secondId = await myId({ value: second.Cookie.split("=")[1] });

  for (const [who, headers] of [["another person", second], ["nobody", {}]]) {
    const status = (await fetch(`${base}/admin`, { headers })).status;
    assert.equal(status, who === "nobody" ? 401 : 404, who);
  }
  assert.equal((await admin("/overview", { headers: second })).status, 404);
  assert.equal((await admin(`/accounts/${secondId}/deletion`, { headers: second })).status, 404);
  // The Operator's own Agent Key is not the Operator.
  const key = await json("/v1/keys", { method: "POST", headers: operator, body: { name: "Operator's agent" } });
  assert.equal((await admin("/overview", { headers: { Authorization: `Bearer ${key.json.secret}` } })).status, 404);
  // Nor is the Operator's Mac app, however its session is sent.
  const desktop = await desktopSession(people.operator);
  assert.equal((await admin("/overview", { headers: { Authorization: `Bearer ${desktop}` } })).status, 404);
  for (const path of ["/admin", "/admin/api/overview"]) {
    const response = await fetch(`${base}${path}`, { headers: { Cookie: `tn_session=${desktop}` } });
    assert.notEqual(response.status, 200, path);
  }
});

/** A desktop session for `person`, through the loopback code. */
async function desktopSession(person) {
  const verifier = randomBytes(32).toString("hex");
  const start = await fetch(`${base}/signin?port=51234&challenge=${sha256hex(verifier)}`, { redirect: "manual" });
  const back = await callback(await googleAnswers(new URL(start.headers.get("location")), person), cookiesOf(start).tn_signin);
  const code = new URL(back.headers.get("location")).searchParams.get("code");
  const traded = await json("/v1/device/session", { method: "POST", body: { code, verifier } });
  assert.equal(traded.status, 200, JSON.stringify(traded.json));
  return traded.json.token;
}

test("Admin shows each Account's email, dates and storage, the Waitlist and the limit, and no content", async () => {
  // The second person makes content Admin must never show.
  const made = await command(second, secondId, "create_task", { title: MARKERS[0], description: MARKERS[1] });
  assert.equal(made.json.ok, true, JSON.stringify(made.json));
  const note = await command(second, secondId, "create_note", { markdown: `# ${MARKERS[2]}`, folderId: null });
  assert.equal(note.json.ok, true, JSON.stringify(note.json));
  assert.equal((await signIn(third)).session, undefined, "past the limit of 2");

  const overview = await admin("/overview", { headers: operator });
  assert.equal(overview.status, 200);
  const { accounts, waitlist, signup_limit, log } = overview.json;
  assert.equal(signup_limit, 2);
  assert.deepEqual(accounts.map((a) => a.email), ["operator@example.test", "second@example.test"]);
  for (const account of accounts) {
    assert.ok(account.created_at > 0 && account.last_active_at > 0);
    assert.ok(account.storage_bytes > 0, JSON.stringify(account));
    assert.equal(account.quota_bytes, 1024 ** 3);
    assert.equal(typeof account.snapshots, "number");
    // Overwritten Versions are counted, never shown (Ticket 07).
    assert.equal(account.overwritten, 0);
  }
  assert.deepEqual(waitlist.map((w) => w.email), ["third@example.test"]);
  assert.equal(log[0].action, "signup_limit_set");
  assert.deepEqual(log[0].detail, { from: 1, to: 2 });

  const preview = await fetch(`${base}/admin/api/accounts/${secondId}/deletion`, { headers: operator });
  const page = await fetch(`${base}/admin`, { headers: operator });
  const script = await fetch(`${base}/admin/admin.js`, { headers: operator });
  for (const [label, text] of [
    ["overview", JSON.stringify(overview.json)],
    ["deletion preview", await preview.text()],
    ["page", await page.text()],
    ["script", await script.text()],
  ]) {
    noContent(label, text);
  }
});

test("a write that would pass the quota is refused plainly, and nothing stored is touched", async () => {
  const before = (await admin("/overview", { headers: operator })).json.accounts.find((a) => a.id === secondId);
  assert.equal((await admin(`/accounts/${secondId}/quota`, { method: "PUT", headers: operator, body: { bytes: -1 } })).status, 400);
  // A quota of exactly what is stored: nothing more fits.
  const set = await admin(`/accounts/${secondId}/quota`, { method: "PUT", headers: operator, body: { bytes: before.storage_bytes } });
  assert.equal(set.status, 200, JSON.stringify(set.json));
  assert.equal(set.json.account.quota_bytes, before.storage_bytes);

  const seq = (await json(`/v1/db/${secondId}/rows`, { headers: second })).json.last_seq;
  const refused = await command(second, secondId, "create_task", { title: "One too many", description: "" });
  assert.equal(refused.status, 507);
  assert.equal(refused.json.error.code, "quota_exceeded");
  assert.match(refused.json.error.message, /storage is full .* ask the Operator for more space/);
  const task = (await json(`/v1/db/${secondId}/rows?table=tasks`, { headers: second })).json.rows[0].row;
  const image = await fetch(
    `${base}/v1/db/${secondId}/images?${new URLSearchParams({ task: task.id, id: randomUUID(), client_change_id: randomUUID(), read_revision: String(seq) })}`,
    { method: "POST", headers: { ...second, "Content-Type": "image/png" }, body: PNG },
  );
  assert.equal(image.status, 507);
  // Nothing changed, and reading still works.
  const after = await json(`/v1/db/${secondId}/rows`, { headers: second });
  assert.equal(after.status, 200);
  assert.equal(after.json.last_seq, seq);

  // The Operator raises it: writing works again.
  await admin(`/accounts/${secondId}/quota`, { method: "PUT", headers: operator, body: { bytes: 1024 ** 3 } });
  assert.equal((await command(second, secondId, "create_task", { title: "Fits again", description: "" })).status, 200);
  const log = (await admin("/overview", { headers: operator })).json.log;
  assert.deepEqual(log.slice(0, 2).map((e) => [e.action, e.account_id]), [
    ["quota_set", secondId],
    ["quota_set", secondId],
  ]);
});

test("Account Deletion shows what goes, needs the email typed, erases everything and logs only counts", async () => {
  // An image, a Snapshot and an Agent Key to erase.
  const rows = (await json(`/v1/db/${secondId}/rows?table=tasks`, { headers: second })).json;
  const upload = await fetch(
    `${base}/v1/db/${secondId}/images?${new URLSearchParams({ task: rows.rows[0].row.id, id: randomUUID(), client_change_id: randomUUID(), read_revision: String(rows.last_seq) })}`,
    { method: "POST", headers: { ...second, "Content-Type": "image/png" }, body: PNG },
  );
  assert.equal(upload.status, 200, await upload.text());
  assert.equal((await json(`/v1/db/${secondId}/snapshots`, { method: "POST", headers: second })).status, 201);
  secondKey = (await json("/v1/keys", { method: "POST", headers: second, body: { name: "Second's agent" } })).json.secret;

  const preview = await admin(`/accounts/${secondId}/deletion`, { headers: operator });
  assert.equal(preview.status, 200);
  assert.equal(preview.json.account.email, "second@example.test");
  assert.equal(preview.json.agent_keys, 1);
  assert.ok(preview.json.sessions >= 1);
  assert.equal(preview.json.images, 1);
  assert.equal(preview.json.image_bytes, PNG.length);
  assert.ok(preview.json.snapshots >= 1);
  assert.ok(preview.json.database_bytes > 0);
  assert.deepEqual(preview.json.shared_lists, []);

  // The wrong email erases nothing.
  const wrong = await admin(`/accounts/${secondId}/deletion`, { method: "POST", headers: operator, body: { email: "operator@example.test" } });
  assert.equal(wrong.status, 400);
  assert.equal((await json("/v1/me", { headers: second })).status, 200);

  const done = await admin(`/accounts/${secondId}/deletion`, { method: "POST", headers: operator, body: { email: " Second@Example.test " } });
  assert.equal(done.status, 200, JSON.stringify(done.json));
  assert.equal(done.json.erased.images, 1);
  assert.equal(done.json.erased.image_bytes, PNG.length);
  assert.equal(done.json.erased.snapshots, preview.json.snapshots);
  assert.ok(done.json.erased.database_bytes > 0);

  // Every door is shut at once.
  assert.equal((await json("/v1/me", { headers: second })).status, 401);
  assert.equal((await json(`/v1/db/${secondId}/rows`, { headers: second })).status, 401);
  const mcp = await fetch(`${base}/mcp`, {
    method: "POST",
    headers: { Authorization: `Bearer ${secondKey}`, Accept: "application/json, text/event-stream", "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
  });
  assert.equal(mcp.status, 401);

  const overview = (await admin("/overview", { headers: operator })).json;
  assert.deepEqual(overview.accounts.map((a) => a.email), ["operator@example.test"]);
  assert.deepEqual(overview.log.slice(0, 2).map((e) => e.action), ["account_deleted", "account_deletion_started"]);
  assert.deepEqual(overview.log[0].detail, done.json.erased);
  assert.ok(!JSON.stringify(overview.log).includes("second@example.test"), "the log keeps no address");
  noContent("log", JSON.stringify(overview.log));

  // The same Google account may start again: a new, empty Account.
  const again = withSession((await signIn(people.second)).session, { Origin: base });
  const againId = await myId({ value: again.Cookie.split("=")[1] });
  assert.notEqual(againId, secondId);
  const fresh = await json(`/v1/db/${againId}/rows?table=tasks`, { headers: again });
  assert.deepEqual(fresh.json.rows, []);
});

test("the privacy page says plainly what is kept, where, who can reach it and how to ask for deletion", async () => {
  const page = await fetch(`${base}/privacy`);
  assert.equal(page.status, 200);
  const text = await page.text();
  for (const needed of [
    "Cloudflare",
    "does not open anyone’s Account",
    "Exclude from AI",
    "privacy-desk@example.test",
    "Deleting your Account",
    "30 days",
  ]) {
    assert.ok(text.includes(needed), needed);
  }
  // Every sign-in page leads to it.
  const cancelled = await fetch(`${base}/auth/callback?error=access_denied`);
  assert.match(await cancelled.text(), /href="\/privacy"/);
});
