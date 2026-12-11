// Runs the core's integration tests inside Durable Objects, in `wrangler
// dev` (Miniflare, local only): each test in a fresh object, so each has an
// empty database of its own. Synthetic data only; nothing is deployed.
//
//   node run-tests.mjs            every test
//   node run-tests.mjs links      the tests whose name contains "links"
//
// A failed assertion panics, and a panic stops the wasm instance without an
// answer: the harness logs `TEST-PANIC {test, panic}` first, and this reads
// it from wrangler's output. Tests that only run on a file are left out by
// `build.rs`, which lists them under "native only" here too.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const port = 8796;
const filter = process.argv[2] ?? "";
const testTimeout = 180_000;
const state = mkdtempSync(join(tmpdir(), "tasknotes-do-tests-"));
const dev = spawn(
  "npx",
  ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1", "--persist-to", state],
  { detached: true, stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, WRANGLER_SEND_METRICS: "false" } },
);
let log = "";
const panics = new Map();
let waiting = null;
function read(chunk) {
  log += chunk;
  let at;
  while ((at = log.indexOf("TEST-PANIC ")) !== -1) {
    const end = log.indexOf("\n", at);
    if (end === -1) break;
    const line = log.slice(at + "TEST-PANIC ".length, end).trim();
    log = log.slice(end + 1);
    try {
      const found = JSON.parse(line.replace(/\x1b\[[0-9;]*m/g, ""));
      panics.set(found.test, found.panic);
      if (waiting?.test === found.test) waiting.abort.abort();
    } catch {
      // A line wrangler broke up: the timeout still ends the test.
    }
  }
  if (log.length > 1_000_000) log = log.slice(-100_000);
}
dev.stdout.on("data", read);
dev.stderr.on("data", read);

async function ready() {
  for (let i = 0; i < 1200; i++) {
    if (log.includes("Ready on")) return;
    if (dev.exitCode !== null) throw new Error(`wrangler dev exited:\n${log}`);
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`wrangler dev did not start:\n${log}`);
}

/** The tests marked `#[cfg(not(target_arch = "wasm32"))]`, by file. */
function nativeOnly() {
  const dir = "../tasknotes-core/tests";
  let count = 0;
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".rs"))) {
    const text = readFileSync(join(dir, file), "utf8");
    if (/^#!\[cfg\(not\(target_arch = "wasm32"\)\)\]/m.test(text)) {
      count += (text.match(/#\[test\]/g) ?? []).length;
      continue;
    }
    count += (text.match(/#\[cfg\(not\(target_arch = "wasm32"\)\)\]\n(?:\s*(?:#\[[^\n]*\]|\/\/\/[^\n]*)\n)*\s*#\[test\]/g) ?? []).length;
  }
  return count;
}

let failed = 1;
try {
  await ready();
  const list = await (await fetch(`http://127.0.0.1:${port}/tests`)).json();
  const tests = list.filter((name) => name.includes(filter));
  const run = Date.now();
  const failures = [];
  const started = performance.now();
  for (const [i, test] of tests.entries()) {
    const [file, ...rest] = test.split("::");
    const name = rest.join("::");
    const abort = new AbortController();
    waiting = { test, abort };
    const timer = setTimeout(() => abort.abort(), testTimeout);
    const t0 = performance.now();
    let outcome;
    try {
      const response = await fetch(
        `http://127.0.0.1:${port}/test/${run}-${i}/${file}/${encodeURIComponent(name)}`,
        { signal: abort.signal },
      );
      const body = await response.text();
      outcome = response.status === 200 && body === "ok" ? null : `answered ${response.status}: ${body}`;
      if (outcome) {
        // A panic can also end in a 500 from the runtime: its message says more.
        for (let k = 0; k < 10 && !panics.has(test); k++) await new Promise((r) => setTimeout(r, 100));
        outcome = panics.get(test) ?? outcome;
      }
    } catch {
      // Give the log a moment: the panic line can trail the abort.
      for (let k = 0; k < 20 && !panics.has(test); k++) await new Promise((r) => setTimeout(r, 100));
      outcome = panics.get(test) ?? `no answer within ${testTimeout / 1000} s`;
    } finally {
      clearTimeout(timer);
    }
    const ms = Math.round(performance.now() - t0);
    if (outcome) {
      failures.push({ test, outcome });
      console.log(`FAIL ${test} (${ms} ms)\n${outcome.replace(/^/gm, "     ")}`);
    } else if (process.env.VERBOSE) {
      console.log(`ok   ${test} (${ms} ms)`);
    }
  }
  const seconds = ((performance.now() - started) / 1000).toFixed(1);
  console.log(
    `\ninside Durable Objects: ${tests.length - failures.length} passed, ${failures.length} failed` +
      ` (${seconds} s); native only: ${nativeOnly()}`,
  );
  for (const { test } of failures) console.log(`  failed: ${test}`);
  failed = failures.length > 0 ? 1 : 0;
} finally {
  stopDev(dev);
  rmSync(state, { recursive: true, force: true });
}
process.exit(failed);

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
