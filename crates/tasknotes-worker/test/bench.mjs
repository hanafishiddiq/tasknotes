// The 5,000-Task numbers (batch 6, Ticket 01): a synthetic Account in
// `wrangler dev` (Miniflare, local only) gets 5,000 Tasks through commands,
// then command round trips, page reads, a Manual Snapshot and a Restore are
// timed. Run with `npm run bench`; it prints one JSON report. Synthetic data
// only; nothing is deployed.
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const TASKS = Number(process.env.BENCH_TASKS ?? 5000);
const port = 8799;
const base = `http://127.0.0.1:${port}`;
const token = randomBytes(32).toString("hex");
const state = mkdtempSync(join(tmpdir(), "tasknotes-bench-"));
const db = `bench-${Date.now()}`;
const auth = { Authorization: `Bearer ${token}` };

writeFileSync(".dev.vars", `TASKNOTES_DEV_TOKEN=${token}\nWRITE_LIMIT=1000000\nAI_LIMIT=1000000\n`, { mode: 0o600 });
const dev = spawn(
  "npx",
  ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1", "--persist-to", state],
  {
    detached: true,
    stdio: ["ignore", "pipe", "pipe"],
    // The dev token reaches the bench's own database (`--features dev-token`).
    env: { ...process.env, TASKNOTES_WORKER_BUILD_FLAGS: "--features dev-token" },
  },
);
let log = "";
dev.stdout.on("data", (d) => (log += d));
dev.stderr.on("data", (d) => (log += d));

const stop = () => {
  stopDev(dev);
  rmSync(".dev.vars", { force: true });
  rmSync(state, { recursive: true, force: true });
};

async function timed(fn) {
  const started = performance.now();
  const value = await fn();
  return [performance.now() - started, value];
}

function summary(ms) {
  const sorted = [...ms].sort((a, b) => a - b);
  const at = (q) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  const round = (x) => Math.round(x * 10) / 10;
  return { n: ms.length, median_ms: round(at(0.5)), p95_ms: round(at(0.95)), max_ms: round(sorted.at(-1)) };
}

let seq = 0;
let changeCount = 0;
async function command(name, args) {
  const response = await fetch(`${base}/v1/db/${db}/commands`, {
    method: "POST",
    headers: { ...auth, "Content-Type": "application/json" },
    body: JSON.stringify({ command: name, args, read_revision: seq, client_change_id: `b-${changeCount++}` }),
  });
  const json = await response.json();
  if (!json.ok) throw new Error(`${name}: ${JSON.stringify(json)}`);
  seq = Math.max(seq, json.seq ?? seq);
  return json.result;
}

async function get(path) {
  const response = await fetch(`${base}${path}`, { headers: auth });
  if (!response.ok) throw new Error(`${path}: ${response.status} ${await response.text()}`);
  return response.json();
}

try {
  for (let i = 0; i < 600 && !log.includes("Ready on"); i++) {
    if (dev.exitCode !== null) throw new Error(`wrangler dev exited:\n${log}`);
    await new Promise((r) => setTimeout(r, 500));
  }
  if (!log.includes("Ready on")) throw new Error(`wrangler dev did not start:\n${log}`);

  const [fillMs, ids] = await timed(async () => {
    const ids = [];
    for (let i = 0; i < TASKS; i++) {
      const task = await command("create_task", {
        title: `Synthetic task ${i}`,
        description: `Synthetic notes for task ${i}, café`,
      });
      ids.push(task);
    }
    return ids;
  });

  // Round trips on the full Account: a new Task, and progress on an old one.
  const creates = [];
  const changes = [];
  for (let i = 0; i < 200; i++) {
    creates.push((await timed(() => command("create_task", { title: `Synthetic extra ${i}`, description: "" })))[0]);
    const task = ids[(i * 37) % ids.length];
    const [ms, changed] = await timed(() =>
      command("change_task", { id: task.id, expectedRevision: task.revision, progress: (i % 9) * 10 + 10 }),
    );
    ids[(i * 37) % ids.length] = changed;
    changes.push(ms);
  }

  // Page reads: the first page, and pages deep into the table.
  const sorted = ids.map((t) => t.id).sort();
  const pages = [];
  for (let i = 0; i < 100; i++) {
    const after = i === 0 ? "" : `&after=${encodeURIComponent(JSON.stringify([sorted[(i * 47) % sorted.length]]))}`;
    const [ms, page] = await timed(() => get(`/v1/db/${db}/rows?table=tasks&limit=100${after}`));
    if (page.rows.length === 0) throw new Error("an empty page");
    pages.push(ms);
  }
  // A whole copy built from scratch: every page of the Tasks table.
  const [copyMs, copied] = await timed(async () => {
    let n = 0;
    let cursor = null;
    do {
      const q = cursor ? `&after=${encodeURIComponent(JSON.stringify(cursor))}` : "";
      const page = await get(`/v1/db/${db}/rows?table=tasks&limit=500${q}`);
      n += page.rows.length;
      cursor = page.next_after;
    } while (cursor);
    return n;
  });

  const [snapshotMs, manual] = await timed(async () => {
    const response = await fetch(`${base}/v1/db/${db}/snapshots`, { method: "POST", headers: auth });
    return response.json();
  });
  const snapshotBytes = (await (await fetch(`${base}/v1/db/${db}/snapshots/${manual.id}`, { headers: auth })).arrayBuffer())
    .byteLength;
  const [restoreMs, restored] = await timed(async () => {
    const response = await fetch(`${base}/v1/db/${db}/snapshots/${manual.id}/restore`, {
      method: "POST",
      headers: auth,
    });
    return response.json();
  });
  if (!restored.ok) throw new Error(`restore: ${JSON.stringify(restored)}`);

  console.log(
    JSON.stringify(
      {
        tasks: TASKS,
        fill: { commands: TASKS, total_s: Math.round(fillMs / 100) / 10, per_command_ms: Math.round((fillMs / TASKS) * 10) / 10 },
        create_task: summary(creates),
        change_task: summary(changes),
        page_read_100_rows: summary(pages),
        full_copy_of_tasks: { rows: copied, total_ms: Math.round(copyMs) },
        manual_snapshot: { ms: Math.round(snapshotMs), bytes: snapshotBytes },
        restore: { ms: Math.round(restoreMs) },
      },
      null,
      2,
    ),
  );
} finally {
  stop();
}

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
