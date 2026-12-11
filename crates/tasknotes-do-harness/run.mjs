// Starts the harness in `wrangler dev` (Miniflare, local only), runs the
// conformance scenario in a fresh Durable Object, and compares the report
// with the native run's (`expected/native.txt`, written by
// `CONFORMANCE_WRITE=1 cargo test --features conformance --test conformance`).
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const port = 8797;
const dev = spawn("npx", ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1"], {
  detached: true,
  stdio: ["ignore", "pipe", "pipe"],
});
let log = "";
dev.stdout.on("data", (d) => (log += d));
dev.stderr.on("data", (d) => (log += d));

async function ready() {
  for (let i = 0; i < 600; i++) {
    if (log.includes("Ready on")) return;
    if (dev.exitCode !== null) throw new Error(`wrangler dev exited:\n${log}`);
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`wrangler dev did not start:\n${log}`);
}

let failed = true;
try {
  await ready();
  const started = performance.now();
  const response = await fetch(`http://127.0.0.1:${port}/run/conformance-${Date.now()}`, {
    signal: AbortSignal.timeout(120_000),
  });
  const actual = await response.text();
  const ms = Math.round(performance.now() - started);
  mkdirSync("actual", { recursive: true });
  writeFileSync("actual/durable-object.txt", actual);
  const expected = readFileSync("expected/native.txt", "utf8");
  if (response.status !== 200) {
    console.error(`harness answered ${response.status}: ${actual}`);
  } else if (actual !== expected) {
    const a = actual.split("\n");
    const e = expected.split("\n");
    for (let i = 0; i < Math.max(a.length, e.length); i++) {
      if (a[i] !== e[i]) {
        console.error(`line ${i + 1} differs:\n  native:         ${e[i]}\n  durable object: ${a[i]}`);
      }
    }
  } else {
    failed = false;
    console.log(`conformance: the Durable Object report matches the native one (${e_lines(expected)} lines, ${ms} ms)`);
  }
} finally {
  stopDev(dev);
}
function e_lines(text) {
  return text.trimEnd().split("\n").length;
}
process.exit(failed ? 1 : 0);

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
