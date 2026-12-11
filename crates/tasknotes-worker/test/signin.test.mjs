// Google sign-in and sessions in `wrangler dev` (batch 6, Ticket 02;
// ADR 0017). A fake Google on the loopback address plays Google's part:
// it checks the client, the redirect address and PKCE as Google does, and
// signs synthetic people in. Nothing reaches Google or Cloudflare.
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

const port = 8796;
const base = `http://127.0.0.1:${port}`;
const clientId = "synthetic-client.apps.example.test";
const clientSecret = randomBytes(24).toString("hex");
const issuer = "https://fake-google.example.test";
const state = mkdtempSync(join(tmpdir(), "tasknotes-signin-"));
let dev;
let log = "";

// --- The fake Google -------------------------------------------------------

const people = {
  operator: { sub: "100000000000000000001", email: "operator@example.test", name: "Synthetic Operator" },
  second: { sub: "100000000000000000002", email: "second@example.test", name: "Synthetic Second" },
};
let next = people.operator;
/** What the fake Google does wrong on purpose for the next token. */
let tamper = {};
const codes = new Map();
const b64url = (data) => Buffer.from(data).toString("base64url");

const google = createServer(async (req, res) => {
  const url = new URL(req.url, "http://fake");
  if (req.method === "GET" && url.pathname === "/auth") {
    const p = url.searchParams;
    const fine =
      p.get("client_id") === clientId &&
      p.get("redirect_uri") === `${base}/auth/callback` &&
      p.get("response_type") === "code" &&
      p.get("scope") === "openid email profile" &&
      p.get("code_challenge_method") === "S256" &&
      p.get("state") &&
      p.get("nonce");
    if (!fine) {
      res.writeHead(400).end("bad authorization request");
      return;
    }
    const code = randomUUID();
    codes.set(code, {
      person: next,
      nonce: p.get("nonce"),
      challenge: p.get("code_challenge"),
      redirect: p.get("redirect_uri"),
    });
    const back = new URL(p.get("redirect_uri"));
    back.searchParams.set("code", code);
    back.searchParams.set("state", p.get("state"));
    res.writeHead(302, { Location: back.toString() }).end();
    return;
  }
  if (req.method === "POST" && url.pathname === "/token") {
    let body = "";
    for await (const chunk of req) body += chunk;
    const form = new URLSearchParams(body);
    const grant = codes.get(form.get("code"));
    codes.delete(form.get("code"));
    const verifier = form.get("code_verifier") ?? "";
    const fine =
      grant &&
      form.get("grant_type") === "authorization_code" &&
      form.get("client_id") === clientId &&
      form.get("client_secret") === clientSecret &&
      form.get("redirect_uri") === grant.redirect &&
      createHash("sha256").update(verifier).digest("base64url") === grant.challenge;
    if (!fine) {
      res.writeHead(400, { "Content-Type": "application/json" }).end('{"error":"invalid_grant"}');
      return;
    }
    const now = Math.floor(Date.now() / 1000);
    const claims = {
      iss: issuer,
      aud: clientId,
      sub: grant.person.sub,
      email: grant.person.email,
      email_verified: true,
      name: grant.person.name,
      nonce: grant.nonce,
      iat: now,
      exp: now + 3600,
      ...tamper,
    };
    const idToken = `${b64url('{"alg":"RS256","typ":"JWT"}')}.${b64url(JSON.stringify(claims))}.${b64url("sig")}`;
    res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify({ id_token: idToken, access_token: "unused" }));
    return;
  }
  res.writeHead(404).end();
});

// --- wrangler dev ---------------------------------------------------------

before(async () => {
  await new Promise((resolve) => google.listen(0, "127.0.0.1", resolve));
  const fake = `http://127.0.0.1:${google.address().port}`;
  writeFileSync(
    ".dev.vars",
    [
      `GOOGLE_CLIENT_ID=${clientId}`,
      `GOOGLE_CLIENT_SECRET=${clientSecret}`,
      `PUBLIC_ORIGIN=${base}`,
      `GOOGLE_AUTH_URL=${fake}/auth`,
      `GOOGLE_TOKEN_URL=${fake}/token`,
      `GOOGLE_ISSUER=${issuer}`,
      "",
    ].join("\n"),
    { mode: 0o600 },
  );
  dev = spawn(
    "npx",
    ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1", "--persist-to", state],
    { detached: true, stdio: ["ignore", "pipe", "pipe"] },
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
  google.close();
  rmSync(".dev.vars", { force: true });
  rmSync(state, { recursive: true, force: true });
});

// --- Helpers ---------------------------------------------------------------

function cookiesOf(response) {
  return Object.fromEntries(
    response.headers.getSetCookie().map((line) => {
      const [pair, ...attributes] = line.split(";").map((part) => part.trim());
      const [name, value] = pair.split("=");
      return [name, { value, attributes }];
    }),
  );
}

/** Starts a sign-in: the Worker's redirect to Google and its state cookie. */
async function begin() {
  const start = await fetch(`${base}/signin`, { redirect: "manual" });
  assert.equal(start.status, 302, `${await start.text()}\n${log.slice(-3000)}`);
  return { start, toGoogle: new URL(start.headers.get("location")), signinCookie: cookiesOf(start).tn_signin };
}

/** Google's answer for `person`: the callback address it sends back to. */
async function googleAnswers(toGoogle, person) {
  next = person;
  const answer = await fetch(toGoogle, { redirect: "manual" });
  assert.equal(answer.status, 302, await answer.text());
  return answer.headers.get("location");
}

async function callback(address, signinCookie) {
  return fetch(address, {
    redirect: "manual",
    headers: signinCookie ? { Cookie: `tn_signin=${signinCookie.value}` } : {},
  });
}

/** A whole sign-in for `person`: the callback's response and the session. */
async function signIn(person) {
  const { toGoogle, signinCookie } = await begin();
  const response = await callback(await googleAnswers(toGoogle, person), signinCookie);
  return { response, session: cookiesOf(response).tn_session };
}

function withSession(session, extra = {}) {
  return { Cookie: `tn_session=${session.value}`, ...extra };
}

let operator;

// --- Tests -----------------------------------------------------------------

test("a Google sign-in creates the Account, and its cookie opens that Account's database only", async () => {
  const { start, toGoogle, signinCookie } = await begin();
  assert.equal(toGoogle.searchParams.get("scope"), "openid email profile");
  assert.equal(toGoogle.searchParams.get("code_challenge_method"), "S256");
  assert.equal(toGoogle.searchParams.get("redirect_uri"), `${base}/auth/callback`);
  assert.ok(toGoogle.searchParams.get("nonce"));
  assert.equal(signinCookie.value, toGoogle.searchParams.get("state"));
  assert.ok(signinCookie.attributes.includes("HttpOnly"));
  assert.ok(signinCookie.attributes.includes("Secure"));
  assert.ok(signinCookie.attributes.includes("SameSite=Lax"));
  assert.ok(start.headers.get("location").startsWith("http://127.0.0.1:"));

  const response = await callback(await googleAnswers(toGoogle, people.operator), signinCookie);
  assert.equal(response.status, 302, await response.text());
  assert.equal(response.headers.get("location"), `${base}/`);
  const session = cookiesOf(response).tn_session;
  assert.match(session.value, /^tns_[0-9a-f]{64}$/);
  for (const attribute of ["HttpOnly", "Secure", "SameSite=Lax", "Path=/", "Max-Age=2592000"]) {
    assert.ok(session.attributes.includes(attribute), `${attribute} in ${session.attributes}`);
  }
  operator = session;

  const me = await (await fetch(`${base}/v1/me`, { headers: withSession(session) })).json();
  assert.equal(me.account.email, "operator@example.test");
  assert.equal(me.account.display_name, "Synthetic Operator");
  const id = me.account.id;

  const created = await fetch(`${base}/v1/db/${id}/commands`, {
    method: "POST",
    headers: withSession(session, { Origin: base, "Content-Type": "application/json" }),
    body: JSON.stringify({
      command: "create_task",
      args: { title: "Synthetic signed-in Task", description: "" },
      read_revision: 0,
      client_change_id: randomUUID(),
    }),
  });
  assert.equal(created.status, 200, await created.clone().text());
  assert.equal((await created.json()).ok, true);

  // The website's cookie is the interface `web`, whatever the client says:
  // `mcp` here would be refused every row.
  const rows = await fetch(`${base}/v1/db/${id}/rows?table=tasks&limit=10`, {
    headers: withSession(session, { "X-Tasknotes-Interface": "mcp" }),
  });
  assert.equal(rows.status, 200, await rows.clone().text());
  assert.deepEqual(
    (await rows.json()).rows.map((row) => row.row.title),
    ["Synthetic signed-in Task"],
  );

  const elsewhere = await fetch(`${base}/v1/db/someone-else/rows?table=tasks`, { headers: withSession(session) });
  assert.equal(elsewhere.status, 404);
  const nobody = await fetch(`${base}/v1/me`);
  assert.equal(nobody.status, 401);
  const forged = await fetch(`${base}/v1/me`, { headers: { Cookie: "tn_session=tns_" + "0".repeat(64) } });
  assert.equal(forged.status, 401);
});

test("the cookie changes nothing from another site", async () => {
  const id = (await (await fetch(`${base}/v1/me`, { headers: withSession(operator) })).json()).account.id;
  for (const origin of ["https://elsewhere.example.test", undefined]) {
    const response = await fetch(`${base}/v1/db/${id}/commands`, {
      method: "POST",
      headers: withSession(operator, {
        ...(origin ? { Origin: origin } : {}),
        "Content-Type": "application/json",
      }),
      body: JSON.stringify({
        command: "create_task",
        args: { title: "Synthetic forged", description: "" },
        read_revision: 0,
        client_change_id: randomUUID(),
      }),
    });
    assert.equal(response.status, 403, `${origin}`);
    assert.equal((await response.json()).error.code, "cross_site");
  }
  const rename = await fetch(`${base}/v1/me`, {
    method: "PATCH",
    headers: withSession(operator, { Origin: "https://elsewhere.example.test" }),
    body: JSON.stringify({ display_name: "Forged" }),
  });
  assert.equal(rename.status, 403);
});

test("a sign-in started elsewhere, used twice, or answered for another sign-in opens nothing", async () => {
  // No state cookie: someone else's sign-in link.
  {
    const { toGoogle } = await begin();
    const response = await callback(await googleAnswers(toGoogle, people.operator), null);
    assert.equal(response.status, 400);
    assert.equal(cookiesOf(response).tn_session, undefined);
  }
  // The same answer twice.
  {
    const { toGoogle, signinCookie } = await begin();
    const address = await googleAnswers(toGoogle, people.operator);
    assert.equal((await callback(address, signinCookie)).status, 302);
    const again = await callback(address, signinCookie);
    assert.equal(again.status, 400);
    assert.equal(cookiesOf(again).tn_session, undefined);
  }
  // An ID token for another sign-in, another client, another issuer, or
  // one already expired.
  for (const wrong of [
    { nonce: "another-sign-in" },
    { aud: "another-client.apps.example.test" },
    { iss: "https://accounts.example.test" },
    { exp: Math.floor(Date.now() / 1000) - 10 },
    { email_verified: false },
  ]) {
    tamper = wrong;
    try {
      const { response, session } = await signIn(people.operator);
      assert.equal(response.status === 400 || response.status === 403, true, JSON.stringify(wrong));
      assert.equal(session, undefined, JSON.stringify(wrong));
    } finally {
      tamper = {};
    }
  }
});

test("past the Sign-up Limit nobody new gets an Account, and is told why", async () => {
  // A new Directory admits only the Operator (ADR 0017).
  const { response, session } = await signIn(people.second);
  assert.equal(response.status, 403);
  assert.match(await response.text(), /Tasknotes is limited to 1 person for now/);
  assert.equal(session, undefined);
  // The Operator still signs in.
  assert.equal((await signIn(people.operator)).response.status, 302);
});

test("the display name can be changed", async () => {
  const change = (name) =>
    fetch(`${base}/v1/me`, {
      method: "PATCH",
      headers: withSession(operator, { Origin: base, "Content-Type": "application/json" }),
      body: JSON.stringify({ display_name: name }),
    });
  const renamed = await change("  Synthetic Renamed  ");
  assert.equal(renamed.status, 200);
  assert.equal((await renamed.json()).account.display_name, "Synthetic Renamed");
  const refused = await change("");
  assert.equal(refused.status, 400);
  assert.equal((await refused.json()).error.code, "invalid_input");
});

test("signing out ends that session only", async () => {
  const other = (await signIn(people.operator)).session;
  const out = await fetch(`${base}/signout`, { method: "POST", headers: withSession(operator, { Origin: base }) });
  assert.equal(out.status, 200);
  assert.ok(cookiesOf(out).tn_session.attributes.includes("Max-Age=0"));
  assert.equal((await fetch(`${base}/v1/me`, { headers: withSession(operator) })).status, 401);
  assert.equal((await fetch(`${base}/v1/me`, { headers: withSession(other) })).status, 200);
});

const sha256hex = (text) => createHash("sha256").update(text).digest("hex");

async function json(path, { method = "GET", headers = {}, body } = {}) {
  const response = await fetch(`${base}${path}`, {
    method,
    headers: { ...headers, ...(body ? { "Content-Type": "application/json" } : {}) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: response.status, json: await response.json() };
}

async function myId(session) {
  return (await json("/v1/me", { headers: withSession(session) })).json.account.id;
}

test("the Mac app signs in through the website and trades a one-time code for a device session", async () => {
  const verifier = randomBytes(32).toString("hex");
  const start = await fetch(`${base}/signin?port=51234&challenge=${sha256hex(verifier)}`, { redirect: "manual" });
  assert.equal(start.status, 302);
  const toGoogle = new URL(start.headers.get("location"));
  const back = await callback(await googleAnswers(toGoogle, people.operator), cookiesOf(start).tn_signin);
  assert.equal(back.status, 302, await back.clone().text());
  // The code goes to the app's loopback port; no cookie is left here.
  const toApp = new URL(back.headers.get("location"));
  assert.equal(`${toApp.protocol}//${toApp.host}${toApp.pathname}`, "http://127.0.0.1:51234/");
  const code = toApp.searchParams.get("code");
  assert.match(code, /^tnc_[0-9a-f]{64}$/);
  assert.equal(cookiesOf(back).tn_session, undefined);

  // Another program that caught the code cannot use it.
  const stolen = await json("/v1/device/session", { method: "POST", body: { code, verifier: "a guess" } });
  assert.equal(stolen.status, 400);
  const traded = await json("/v1/device/session", { method: "POST", body: { code, verifier } });
  assert.equal(traded.status, 200, JSON.stringify(traded.json));
  assert.match(traded.json.token, /^tns_[0-9a-f]{64}$/);
  assert.equal(traded.json.account.email, "operator@example.test");
  const again = await json("/v1/device/session", { method: "POST", body: { code, verifier } });
  assert.equal(again.status, 400);

  // The device session is the Mac app: it reads every row, with no Origin.
  const device = { Authorization: `Bearer ${traded.json.token}` };
  const id = traded.json.account.id;
  const rows = await json(`/v1/db/${id}/rows?table=notes&limit=5`, { headers: device });
  assert.equal(rows.status, 200, JSON.stringify(rows.json));

  // A port below 1024 or a missing challenge starts nothing.
  for (const query of ["port=80&challenge=" + sha256hex(verifier), "port=51234"]) {
    const refused = await fetch(`${base}/signin?${query}`, { redirect: "manual" });
    assert.equal(refused.status, 400, query);
  }
});

test("an Agent Key is shown once, acts as AI only, and is refused as soon as it is revoked", async () => {
  const session = (await signIn(people.operator)).session;
  const id = await myId(session);
  const person = withSession(session, { Origin: base });

  const created = await json("/v1/keys", { method: "POST", headers: person, body: { name: "Synthetic agent" } });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  const secret = created.json.secret;
  assert.match(secret, /^tnk_[0-9a-f]{64}$/);
  const keyId = created.json.key.id;

  // Listed with its last use, never its secret.
  const listed = await json("/v1/keys", { headers: person });
  assert.deepEqual(listed.json.keys.map((key) => key.name), ["Synthetic agent"]);
  assert.equal(JSON.stringify(listed.json).includes(secret.slice(4)), false);
  assert.equal(listed.json.keys[0].last_used_at, null);

  const agent = { Authorization: `Bearer ${secret}` };
  const made = await json(`/v1/db/${id}/commands`, {
    method: "POST",
    headers: { ...agent, Origin: "https://anywhere.example.test" },
    body: {
      command: "create_task",
      args: { title: "Synthetic by an agent", description: "" },
      read_revision: 0,
      client_change_id: randomUUID(),
    },
  });
  assert.equal(made.status, 200, JSON.stringify(made.json));
  assert.equal(made.json.ok, true, JSON.stringify(made.json));

  // AI never reads every row, cannot claim to be a window, and does not
  // manage the Account.
  const rows = await json(`/v1/db/${id}/rows?table=notes`, { headers: agent });
  assert.deepEqual([rows.status, rows.json.error.code], [403, "desktop_only"]);
  const posing = await json(`/v1/db/${id}/rows?table=notes`, {
    headers: { ...agent, "X-Tasknotes-Interface": "desktop" },
  });
  assert.equal(posing.status, 400);
  for (const [path, method] of [["/v1/keys", "GET"], ["/v1/me", "GET"], [`/v1/keys/${keyId}`, "DELETE"]]) {
    assert.equal((await json(path, { method, headers: agent })).status, 403, path);
  }
  // Another Account's database is not there for it.
  assert.equal((await json("/v1/db/someone-else/rows", { headers: agent })).status, 404);

  // The Audit Entry names the key, the interface and the Account.
  const audit = await json(`/v1/db/${id}/rows?table=audit_entries&limit=500`, { headers: person });
  const entry = audit.json.rows.map((r) => r.row).findLast((row) => row.action === "task.create");
  assert.deepEqual(
    [entry.interface, entry.agent_key, entry.account_id],
    ["mcp", "Synthetic agent", id],
  );
  const used = await json("/v1/keys", { headers: person });
  assert.equal(typeof used.json.keys[0].last_used_at, "number");

  const revoked = await json(`/v1/keys/${keyId}`, { method: "DELETE", headers: person });
  assert.equal(revoked.status, 200, JSON.stringify(revoked.json));
  const after = await json(`/v1/db/${id}/rows?table=tasks`, { headers: agent });
  assert.equal(after.status, 401);
  assert.deepEqual((await json("/v1/keys", { headers: person })).json.keys, []);
});

test("without the tests' own build, a dev token opens nothing", async () => {
  const response = await fetch(`${base}/v1/db/any-database/rows`, {
    headers: { Authorization: `Bearer ${"d".repeat(64)}`, "X-Tasknotes-Interface": "desktop" },
  });
  assert.equal(response.status, 401);
});

/** Stops `wrangler dev` and everything it started (see api.test.mjs). */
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
