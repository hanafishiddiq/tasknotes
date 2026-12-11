// Google sign-in, sessions, the desktop sign-in and Agent Keys in
// `wrangler dev` (batch 6, Ticket 02; ADR 0017, 0018), against the fake
// Google in `world.mjs`. Synthetic people only.
import { test } from "node:test";
import assert from "node:assert/strict";
import { randomBytes, randomUUID } from "node:crypto";
import { world } from "./world.mjs";

const {
  base,
  people,

  setTamper,
  cookiesOf,
  begin,
  googleAnswers,
  callback,
  signIn,
  withSession,
  sha256hex,
  json,
  myId,
} = world(8796);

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

  const meResponse = await fetch(`${base}/v1/me`, { headers: withSession(session) });
  // The cookie rolls with the session: every answer sends it again.
  const rolled = cookiesOf(meResponse).tn_session;
  assert.equal(rolled?.value, session.value, "the cookie is sent again");
  for (const attribute of ["HttpOnly", "Secure", "SameSite=Lax", "Path=/", "Max-Age=2592000"]) {
    assert.ok(rolled.attributes.includes(attribute), `${attribute} in ${rolled.attributes}`);
  }
  const me = await meResponse.json();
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
    setTamper(wrong);
    try {
      const { response, session } = await signIn(people.operator);
      assert.equal(response.status === 400 || response.status === 403, true, JSON.stringify(wrong));
      assert.equal(session, undefined, JSON.stringify(wrong));
    } finally {
      setTamper({});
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
  // The Mac says which time zone it follows, and the Directory keeps it.
  assert.equal((await json("/v1/me", { headers: device })).json.account.time_zone, null);
  const zone = await json(`/v1/db/${id}/commands`, {
    method: "POST",
    headers: device,
    body: {
      command: "set_time_zone",
      args: { timeZone: "Asia/Jakarta", expectedRevision: 1 },
      read_revision: 0,
      client_change_id: randomUUID(),
    },
  });
  assert.equal(zone.json.ok, true, JSON.stringify(zone.json));
  assert.equal((await json("/v1/me", { headers: device })).json.account.time_zone, "Asia/Jakarta");
  // A desktop session is never the website's cookie, nor a website
  // session a Bearer token.
  const asCookie = await fetch(`${base}/v1/me`, { headers: { Cookie: `tn_session=${traded.json.token}` } });
  assert.equal(asCookie.status, 401);
  const web = (await signIn(people.operator)).session;
  assert.equal((await json("/v1/me", { headers: { Authorization: `Bearer ${web.value}` } })).status, 401);
  // A desktop session's answers set no cookie.
  const fromApp = await fetch(`${base}/v1/db/${id}/rows?table=notes&limit=5`, { headers: device });
  assert.equal(cookiesOf(fromApp).tn_session, undefined);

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
