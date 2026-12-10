# Durable Object conformance harness (batch 6, Ticket 01)

Runs `tasknotes_core::conformance` inside a SQLite-backed Durable Object in
`wrangler dev` (Miniflare, local only; never deployed), through the core's
Durable Object storage backend, and compares the report with the same
scenario run on a file. Synthetic data only.

```bash
# 1. The native run records the expected report
cd crates/tasknotes-core
CONFORMANCE_WRITE=1 cargo test --features conformance --test conformance

# 2. The Durable Object run must match it line for line
cd ../tasknotes-do-harness
npm install
npm test
```

Needs the `wasm32-unknown-unknown` target and `worker-build` 0.9
(`cargo install worker-build --version 0.9.0`). `actual/` holds the last
Durable Object report.

The harness is known to catch a broken backend:
- with integers bound as JavaScript numbers (rule 4 switched off), the run
  fails with "column 2 holds real, not integer";
- with a Bulk Change rehearsal no longer rolled back inside a command, it
  fails with `stale_preview`.
