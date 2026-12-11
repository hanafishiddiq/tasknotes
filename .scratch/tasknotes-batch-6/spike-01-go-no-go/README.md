# Ticket 01, Step 0: Durable Object go/no-go probe

A throwaway Worker (workers-rs 0.9.0) with one SQLite-backed Durable Object, built to answer the three go/no-go questions of `../issues/01-core-on-cloudflare.md` before the core is ported. The verdict and the evidence summary are in that ticket's Comments; the full output of each run is in `evidence/`. Synthetic data only. Not part of the product: Step 1 replaces it.

## What is here

| Path | What it is |
|---|---|
| `src/lib.rs` | The Worker and the Durable Object: the hand-written `transactionSync` binding, the transaction scenarios, and an `exec` probe that runs SQL through workers-rs `SqlStorage::exec` |
| `trace/` | How the core's SQL was captured: a patch that traces every statement the core prepares, and the three example programs run against it |
| `gen_fixtures.py` | Turns the traces into `fixtures/`: the migration chain, the v28 schema, every distinct statement, the named limit checks, and synthetic rows with their native SQLite answers |
| `drive.mjs` | Runs every probe against a Worker and writes `evidence/<target>.json` and `.md` |
| `evidence/local.*` | `wrangler dev` (Miniflare), 2026-12-09 |
| `evidence/remote.*` | A throwaway Worker on the owner's Cloudflare account, deleted after the run, 2026-12-09 |

## Reproduce

```bash
# 1. Trace the core (outside the repo)
cp -R ../../../crates/tasknotes-core /tmp/core-trace && cd /tmp/core-trace
patch -p3 < <spike>/trace/tasks-rs-trace.patch
patch -p3 < <spike>/trace/cargo-toml-trace.patch
mkdir -p examples && cp <spike>/trace/*.rs examples/
SPIKE_TRACE=/tmp/migration-chain.jsonl cargo run --example fresh -- /tmp/mig.db
SPIKE_TRACE=/tmp/all.jsonl cargo test
SPIKE_TRACE=/tmp/worst.jsonl cargo run --example worst -- /tmp/worst.db
cp /tmp/mig.db /tmp/v28.db
cargo run --example analyze -- /tmp/v28.db /tmp/all.jsonl > /tmp/all-analyzed.jsonl
cargo run --example analyze -- /tmp/v28.db /tmp/worst.jsonl > /tmp/worst-analyzed.jsonl

# 2. Fixtures
cd <spike> && python3 -I gen_fixtures.py /tmp/migration-chain.jsonl /tmp/all-analyzed.jsonl /tmp/worst-analyzed.jsonl /tmp/mig.db fixtures

# 3. Local run (needs the wasm32-unknown-unknown target and `cargo install worker-build`)
npm install
printf 'SPIKE_TOKEN=%s\n' "$(openssl rand -hex 24)" > .dev.vars
npx wrangler dev --port 8787 --ip 127.0.0.1
SPIKE_TOKEN=<token> SPIKE_TARGET=local node drive.mjs

# 4. Remote run: deploy, set the token, drive, then delete
npx wrangler deploy && npx wrangler secret put SPIKE_TOKEN
SPIKE_URL=https://tasknotes-do-go-no-go.<subdomain>.workers.dev SPIKE_TOKEN=<token> SPIKE_TARGET=remote node drive.mjs
# teardown: redeploy with a [[migrations]] tag "v2" deleted_classes = ["Probe"] and no binding, then
npx wrangler delete --name tasknotes-do-go-no-go
```

The Worker refuses every request without the `x-spike-token` header, because its `exec` probe runs any SQL.
