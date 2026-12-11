// The Mac app in an Account (batch 6, Ticket 03; ADR 0016, 0017, 0020):
// `tasknotes-client`'s suite runs against `wrangler dev`. Its tests sign in
// as the app does, through a browser and a loopback port; here a fake
// browser follows the sign-in address through the fake Google and lands on
// that port. The same name is the same Google account, so two devices of
// one person share an Account. Synthetic people and data only.
import { test, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { createHash } from "node:crypto";
import { world } from "./world.mjs";

const { base, people, signIn, withSession, json, googleAnswers, callback, cookiesOf } = world(8801, {
  OPERATOR_EMAIL: "operator@example.test",
});

let browser;
let browserUrl;
// The fake Google signs in one person at a time.
let queue = Promise.resolve();

/** A synthetic Google account for `name`: the same name, the same account. */
function personNamed(name) {
  const digits = BigInt("0x" + createHash("sha256").update(name).digest("hex").slice(0, 15)).toString();
  return { sub: `3${digits.padStart(20, "0")}`, email: `${name}@example.test`, name: `Synthetic ${name.split("-")[0]}` };
}

/** What a browser does with the app's sign-in address. */
async function open(url, person) {
  const start = await fetch(url, { redirect: "manual" });
  assert.equal(start.status, 302, await start.text());
  const back = await callback(await googleAnswers(new URL(start.headers.get("location")), person), cookiesOf(start).tn_signin);
  assert.equal(back.status, 302, await back.text());
  const toApp = back.headers.get("location");
  assert.ok(toApp.startsWith("http://127.0.0.1:"), toApp);
  const landed = await fetch(toApp);
  const page = await landed.text();
  assert.equal(landed.status, 200, page);
  assert.match(page, /close this tab/);
}

let ready;
const setUp = () => (ready ??= start());

async function start() {
  // The operator lifts the Sign-up Limit so every test gets its own Account.
  const operator = withSession((await signIn(people.operator)).session, { Origin: base });
  const lifted = await json("/admin/api/signup-limit", { method: "PUT", headers: operator, body: { limit: null } });
  assert.equal(lifted.status, 200, JSON.stringify(lifted.json));
  browser = createServer((req, res) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      const { url, person } = JSON.parse(body);
      const job = queue.then(() => open(url, personNamed(person)));
      queue = job.catch(() => {});
      job.then(
        () => res.writeHead(200).end("{}"),
        (error) => res.writeHead(500).end(String(error)),
      );
    });
  });
  await new Promise((resolve) => browser.listen(0, "127.0.0.1", resolve));
  browserUrl = `http://127.0.0.1:${browser.address().port}/open`;
}

after(() => browser?.close());

function cargoTest(...only) {
  return new Promise((resolve, reject) => {
    const child = spawn(
      "cargo",
      ["test", "--manifest-path", "../tasknotes-client/Cargo.toml", "--test", "online", "--", "--nocapture", "--test-threads=1", ...only],
      {
        env: { ...process.env, TASKNOTES_TEST_URL: base, TASKNOTES_TEST_BROWSER: browserUrl },
        stdio: ["ignore", "pipe", "pipe"],
      },
    );
    let out = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (out += d));
    child.on("error", reject);
    child.on("close", (code) => resolve({ code, out }));
  });
}

test("the Mac app's suite passes against the Account", async (t) => {
  await setUp();
  const { code, out } = await cargoTest();
  assert.equal(code, 0, out.slice(-8000));
  assert.match(out, /test result: ok\. 6 passed/);
  // Recorded for the ticket: the live-update latency and the move's counts.
  for (const [line] of out.matchAll(/(LIVE-UPDATE|MOVE-COUNTS)[^\n]*/g)) t.diagnostic(line);
});

// The owner's dry run of the move (ADR 0020), only when asked for:
// `TASKNOTES_DRY_RUN_DB=<a copy of a real database, outside the repository>
// node --test --test-name-pattern "dry run" test/desktop.test.mjs`.
// The copy moves into a fresh synthetic Account here; nothing leaves this
// Mac, and wrangler dev's state is removed when the run ends.
test("a dry run of the move", { skip: !process.env.TASKNOTES_DRY_RUN_DB }, async (t) => {
  await setUp();
  const { code, out } = await cargoTest("--ignored", "--exact", "a_dry_run_of_the_move");
  assert.equal(code, 0, out.slice(-8000));
  assert.match(out, /test result: ok\. 1 passed/);
  for (const [line] of out.matchAll(/DRY-RUN-[A-Z]+[^\n]*/g)) t.diagnostic(line);
});

