// The world the sign-in and MCP tests run in (batch 6, Ticket 02): a fake
// Google on the loopback address that checks the client, the redirect
// address and PKCE as Google does and signs synthetic people in, and the
// Worker in `wrangler dev` pointed at it. Nothing reaches Google or
// Cloudflare. Call `world(port, vars)` at the top of a test file; `vars`
// adds to or overrides the Worker's variables (the rate limits default
// high here, so only the tests that mean to reach them do). `https` serves
// the Worker with wrangler's own local certificate: WebKit keeps the
// session cookie (`Secure`) only over HTTPS, even on this computer. `host`
// gives the Worker a name instead of the loopback address, which this
// process finds here (and the fake Google one, google.test); a browser needs a proxy that does the same.
import { after, before } from "node:test";
import assert from "node:assert/strict";
import dns from "node:dns";
import { spawn } from "node:child_process";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

export function world(port, vars = {}, { https = false, host = "127.0.0.1" } = {}) {
const base = `${https ? "https" : "http"}://${host}:${port}`;
if (host !== "127.0.0.1") {
  const { lookup } = dns;
  dns.lookup = (name, ...rest) => lookup([host, "google.test"].includes(name) ? "127.0.0.1" : name, ...rest);
}
// Only this test process, and only for that certificate made here.
if (https) process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";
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
      `GOOGLE_AUTH_URL=${host === "127.0.0.1" ? fake : fake.replace("127.0.0.1", "google.test")}/auth`,
      `GOOGLE_TOKEN_URL=${fake}/token`,
      `GOOGLE_ISSUER=${issuer}`,
      ...Object.entries({
        SIGN_IN_LIMIT: 1000,
        REQUEST_LIMIT: 100000,
        WRITE_LIMIT: 100000,
        AI_LIMIT: 100000,
        ...vars,
      }).map(([name, value]) => `${name}=${value}`),
      "",
    ].join("\n"),
    { mode: 0o600 },
  );
  dev = spawn(
    "npx",
    ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1", "--persist-to", state, ...(https ? ["--local-protocol", "https"] : [])],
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
  google.closeAllConnections();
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

return {
  base,
  people,
  log: () => log,
  /** Whom the fake Google signs in next, for a browser that goes there itself. */
  setNext: (person) => {
    next = person;
  },
  setTamper: (wrong) => {
    tamper = wrong;
  },
  cookiesOf,
  begin,
  googleAnswers,
  callback,
  signIn,
  withSession,
  sha256hex,
  json,
  myId,
};
}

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
