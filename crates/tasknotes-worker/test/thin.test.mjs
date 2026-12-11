// The CLI and the stdio MCP as thin clients (batch 6, Ticket 02 step F;
// ADR 0018): the existing `tasknotes-cli` and `tasknotes-mcp` suites run
// against `wrangler dev`, each test on a fresh synthetic Account reached with
// its own Agent Key (tests that also open the store directly return early;
// without the Worker, both suites run in-process on the same code), and
// the CLI's own Account behaviour is checked here: `/cli` takes an Agent Key
// only, a change is audited under the key and the interface `cli`, `access
// grant` points to Agent Keys, Backups are the Account's Snapshots, and an
// export written here leaves Notes marked Exclude from AI out.
// Synthetic people and data only.
import { test, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { world } from "./world.mjs";

const { base, people, signIn, withSession, json, myId } = world(8800, {
  OPERATOR_EMAIL: "operator@example.test",
});

// --- Minting an Account and an Agent Key for each Rust test ----------------

let mint;
let mintUrl;
let minted = 0;
// The fake Google signs in one person at a time.
let queue = Promise.resolve();

async function newAgent(name) {
  minted += 1;
  const person = {
    sub: String(200000000000000000000n + BigInt(minted)),
    email: `agent-${minted}-${randomUUID().slice(0, 8)}@example.test`,
    name: `Synthetic Agent ${minted}`,
  };
  const { session } = await signIn(person);
  assert.ok(session, "signed in");
  const headers = withSession(session, { Origin: base });
  const created = await json("/v1/keys", { method: "POST", headers, body: { name } });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  return { id: await myId(session), person: headers, key: created.json.secret };
}

// Set up once, in the first test: `world`'s own hook starts `wrangler dev`
// after any hook of this file.
let ready;
let operator;
const setUp = () => (ready ??= start());

async function start() {
  // The operator lifts the Sign-up Limit so every test gets its own Account.
  operator = withSession((await signIn(people.operator)).session, { Origin: base });
  const lifted = await json("/admin/api/signup-limit", { method: "PUT", headers: operator, body: { limit: null } });
  assert.equal(lifted.status, 200, JSON.stringify(lifted.json));
  mint = createServer((req, res) => {
    const job = queue.then(() => newAgent("Synthetic test agent"));
    queue = job.catch(() => {});
    job.then(
      ({ key }) => res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify({ secret: key })),
      (error) => res.writeHead(500).end(String(error)),
    );
  });
  await new Promise((resolve) => mint.listen(0, "127.0.0.1", resolve));
  mintUrl = `http://127.0.0.1:${mint.address().port}/key`;
}

after(() => mint?.close());

/** `cargo test` for one crate against the Account; its output. */
function cargoTest(crate) {
  return new Promise((resolve, reject) => {
    const child = spawn("cargo", ["test", "--manifest-path", `../${crate}/Cargo.toml`, "--tests", "--no-fail-fast"], {
      env: { ...process.env, TASKNOTES_TEST_URL: base, TASKNOTES_TEST_MINT: mintUrl },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let out = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (out += d));
    child.on("error", reject);
    child.on("close", (code) => resolve({ code, out }));
  });
}

/** How many tests passed in every `test result:` line. */
const passed = (out) => [...out.matchAll(/test result: ok\. (\d+) passed/g)].reduce((n, m) => n + Number(m[1]), 0);

test("the CLI suite passes against the Account", async () => {
  await setUp();
  const { code, out } = await cargoTest("tasknotes-cli");
  assert.equal(code, 0, out.slice(-6000));
  assert.ok(passed(out) >= 61, out.slice(-2000));
});

test("the stdio MCP suite passes against the Account", async () => {
  await setUp();
  const { code, out } = await cargoTest("tasknotes-mcp");
  assert.equal(code, 0, out.slice(-6000));
  assert.ok(passed(out) >= 47, out.slice(-2000));
});

// --- The CLI's own Account behaviour ----------------------------------------

const CLI = "../tasknotes-cli/target/debug/tasknotes";

/** Run the built CLI with `key`; its exit code and JSON envelope. */
function cli(key, args, extra = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(CLI, args, {
      env: {
        PATH: process.env.PATH,
        HOME: tmpdir(),
        TASKNOTES_URL: base,
        ...(key ? { TASKNOTES_AGENT_KEY: key } : {}),
        ...extra,
      },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let out = "";
    let err = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (err += d));
    child.on("error", reject);
    child.on("close", (code) => {
      assert.equal(err, "", "nothing on stderr");
      resolve({ code, json: JSON.parse(out) });
    });
  });
}

async function command(person, id, name, args) {
  const rows = await json(`/v1/db/${id}/rows`, { headers: person });
  const answer = await json(`/v1/db/${id}/commands`, {
    method: "POST",
    headers: person,
    body: { command: name, args, read_revision: rows.json.last_seq, client_change_id: randomUUID() },
  });
  assert.equal(answer.json.ok, true, `${name}: ${JSON.stringify(answer.json)}`);
  return answer.json.result;
}

test("a CLI change is the Account's, audited under the key and the interface cli", async () => {
  await setUp();
  assert.ok(existsSync(CLI), "the CLI was built by the suite above");
  const { id, person, key } = await queue.then(() => newAgent("Claude Code on the laptop"));
  const made = await cli(key, ["task", "create", "--title", "Synthetic thin-client task"]);
  assert.equal(made.code, 0, JSON.stringify(made.json));
  const rows = await json(`/v1/db/${id}/rows?table=tasks`, { headers: person });
  assert.ok(rows.json.rows.some((r) => r.row.title === "Synthetic thin-client task"), "the website sees it");
  const audit = await json(`/v1/db/${id}/rows?table=audit_entries&limit=500`, { headers: person });
  const entry = audit.json.rows.map((r) => r.row).findLast((row) => row.action === "task.create");
  assert.deepEqual([entry.interface, entry.agent_key, entry.account_id], ["cli", "Claude Code on the laptop", id]);
  // The same change reads back through the CLI's own audit list.
  const listed = await cli(key, ["audit", "list"]);
  assert.ok(listed.json.items.some((e) => e.agent_key === "Claude Code on the laptop" && e.interface === "cli"));

  const status = await cli(key, ["access", "status"]);
  assert.deepEqual(status.json.item, { cli: true, mcp: true, account: base, agent_key: "environment" });
  const grant = await cli(key, ["access", "grant"]);
  assert.equal(grant.code, 5);
  assert.equal(grant.json.error.code, "uses_agent_key");
  assert.match(grant.json.error.message, /Agent Keys/);
  const backups = await cli(key, ["backup", "list"]);
  assert.equal(backups.json.error.code, "desktop_only");
  assert.match(backups.json.error.message, /Snapshots/);

  // A CLI write counts against the Account's quota; a read does not.
  const full = await json(`/admin/api/accounts/${id}/quota`, { method: "PUT", headers: operator, body: { bytes: 1 } });
  assert.equal(full.status, 200, JSON.stringify(full.json));
  const refused = await cli(key, ["task", "create", "--title", "One too many"]);
  assert.equal(refused.json.error.code, "quota_exceeded", JSON.stringify(refused.json));
  assert.equal((await cli(key, ["task", "list"])).code, 0);
});

test("an export through the CLI is written here, and leaves excluded Notes out", async () => {
  await setUp();
  const { id, person, key } = await queue.then(() => newAgent("Synthetic exporter"));
  await command(person, id, "create_note", { markdown: "# Shared synthetic plan\n\nGarden", folderId: null });
  const hidden = await command(person, id, "create_note", { markdown: "# Hidden synthetic diary\n\nsecret-7781", folderId: null });
  await command(person, id, "set_note_exclude_from_ai", { id: hidden.id, excludeFromAi: true });
  const dir = mkdtempSync(join(tmpdir(), "tasknotes-thin-"));
  try {
    const out = join(dir, "export.json");
    const done = await cli(key, ["export", "json", "--out", out]);
    assert.equal(done.code, 0, JSON.stringify(done.json));
    assert.equal(done.json.item.notes, 1);
    assert.equal(done.json.item.private_notes, 0);
    const text = readFileSync(out, "utf8");
    assert.ok(text.includes("Shared synthetic plan"));
    for (const leak of ["secret-7781", "Hidden synthetic diary", hidden.id]) assert.ok(!text.includes(leak), leak);
    // An existing file is never overwritten.
    const again = await cli(key, ["export", "json", "--out", out]);
    assert.equal(again.json.error.code, "invalid_input");
    const markdown = await cli(key, ["export", "markdown", "--out", join(dir, "notes")]);
    assert.equal(markdown.code, 0, JSON.stringify(markdown.json));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("only an Agent Key opens /cli, and a website session is not one", async () => {
  await setUp();
  const { person } = await queue.then(() => newAgent("Synthetic door test"));
  const body = { args: ["task", "list"] };
  assert.equal((await json("/cli", { method: "POST", body })).status, 401);
  assert.equal((await json("/cli", { method: "POST", headers: person, body })).status, 401);
  assert.equal((await json("/cli", { method: "POST", headers: { Authorization: "Bearer tnk_wrong" }, body })).status, 401);
  // The database's own address has no CLI door.
  const { id, key } = await queue.then(() => newAgent("Synthetic door test 2"));
  const direct = await json(`/v1/db/${id}/cli`, { method: "POST", headers: { Authorization: `Bearer ${key}` }, body });
  assert.equal(direct.status, 404);
  // A key that is not an Agent Key's shape is refused before anything is sent.
  const wrong = await cli("tns_not-a-key", ["task", "list"]);
  assert.equal(wrong.code, 6);
  assert.equal(wrong.json.error.code, "not_signed_in");
  // A plain-HTTP address that is not this computer's is refused.
  const clear = await cli(key, ["task", "list"], { TASKNOTES_URL: "http://tasknotes.example.test" });
  assert.equal(clear.code, 7);
  assert.equal(clear.json.error.code, "not_configured");
});
