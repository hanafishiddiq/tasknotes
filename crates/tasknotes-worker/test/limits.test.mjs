// Rate limits in `wrangler dev` (batch 6, Ticket 02; ADR 0017): sign-ins
// and signed-in requests per address, writes and AI requests per Account,
// each answered with 429 and `Retry-After`. The limits are set low here so
// they are reached; the defaults are 20 sign-ins per 10 minutes, 1,200
// requests, 600 writes and 300 AI requests a minute. Synthetic people only.
import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { world } from "./world.mjs";

const { base, people, signIn, withSession, json, myId } = world(8799, {
  SIGN_IN_LIMIT: 4,
  WRITE_LIMIT: 5,
  AI_LIMIT: 6,
  REQUEST_LIMIT: 60,
});

let person;
let id;

function limited(response, label) {
  assert.equal(response.status, 429, label);
  const wait = Number(response.headers.get("retry-after"));
  assert.ok(wait >= 1 && wait <= 600, `${label}: Retry-After ${wait}`);
}

test("sign-ins from one address are limited, and a signed-in person is not stopped by it", async () => {
  const session = (await signIn(people.operator)).session;
  person = withSession(session, { Origin: base });
  id = await myId(session);
  for (let i = 0; i < 3; i++) {
    assert.equal((await fetch(`${base}/signin`, { redirect: "manual" })).status, 302, `sign-in ${i + 2}`);
  }
  const fifth = await fetch(`${base}/signin`, { redirect: "manual" });
  limited(fifth, "the fifth sign-in");
  assert.match(await fifth.text(), /Too many sign-ins/);
  assert.equal((await json("/v1/me", { headers: person })).status, 200);
});

test("an Account's writes are limited per minute; reading goes on", async () => {
  const write = () =>
    fetch(`${base}/v1/db/${id}/commands`, {
      method: "POST",
      headers: { ...person, "Content-Type": "application/json" },
      body: JSON.stringify({
        command: "create_task",
        args: { title: "Synthetic burst", description: "" },
        read_revision: 0,
        client_change_id: randomUUID(),
      }),
    });
  for (let i = 0; i < 5; i++) assert.equal((await write()).status, 200, `write ${i + 1}`);
  const sixth = await write();
  limited(sixth, "the sixth write");
  assert.equal((await sixth.json()).error.code, "rate_limited");
  assert.equal((await json(`/v1/db/${id}/rows`, { headers: person })).status, 200);
});

test("AI requests are limited per Account", async () => {
  const key = (await json("/v1/keys", { method: "POST", headers: person, body: { name: "Synthetic burst agent" } })).json.secret;
  const list = () =>
    fetch(`${base}/mcp`, {
      method: "POST",
      headers: { Authorization: `Bearer ${key}`, Accept: "application/json, text/event-stream", "Content-Type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
    });
  for (let i = 0; i < 6; i++) assert.equal((await list()).status, 200, `AI request ${i + 1}`);
  limited(await list(), "the seventh AI request");
});

test("signed-in requests from one address are limited", async () => {
  let refused;
  for (let i = 0; i < 61 && !refused; i++) {
    const response = await fetch(`${base}/v1/me`, { headers: person });
    if (response.status === 429) refused = response;
    else assert.equal(response.status, 200);
  }
  assert.ok(refused, "no 429 within the limit");
  limited(refused, "past the request limit");
  assert.equal((await refused.json()).error.code, "rate_limited");
});
