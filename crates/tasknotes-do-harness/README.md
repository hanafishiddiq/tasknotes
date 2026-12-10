# Durable Object harness (batch 6, Ticket 01)

Runs the core inside SQLite-backed Durable Objects in `wrangler dev`
(Miniflare, local only; never deployed), through the core's Durable Object
storage backend. Synthetic data only.

```bash
cd crates/tasknotes-do-harness
npm install
npm test                 # both runs below
npm run conformance      # 1. the conformance scenario
npm run core-tests       # 2. the core's integration tests
node run-tests.mjs links # only the tests whose name contains "links"
```

Needs the `wasm32-unknown-unknown` target and `worker-build` 0.9
(`cargo install worker-build --version 0.9.0`).

## 1. The conformance scenario

`run.mjs` runs `tasknotes_core::conformance` in a fresh Durable Object and
compares the report, line for line, with the same scenario run on a file
(`expected/native.txt`). To record that report again:

```bash
cd crates/tasknotes-core
CONFORMANCE_WRITE=1 cargo test --features conformance --test conformance
```

`actual/` holds the last Durable Object report. The run is known to catch a
broken backend:
- with integers bound as JavaScript numbers (rule 4 switched off), it fails
  with "column 2 holds real, not integer";
- with a Bulk Change rehearsal no longer rolled back inside a command, it
  fails with `stale_preview`.

## 2. The core's integration tests

`build.rs` brings in `crates/tasknotes-core/tests/*.rs`, and `run-tests.mjs`
runs each test in a Durable Object of its own, so each starts from an empty
database.
- **One way to open a test database.** The tests open their database through
  `tests/support` (`TestDb`, `open`, `open_as`, `sql`). On a file that is a
  temporary folder; here it is the object's own storage.
- **Native-only tests.** A test that can only run on a file is marked
  `#[cfg(not(target_arch = "wasm32"))]`, with a comment saying why. It still
  runs natively, and the run's summary counts it.
- **Failures.** A failed assertion panics, and a panic stops the wasm
  instance without an answer. The harness first logs
  `TEST-PANIC {test, panic}`, and the runner reports that message. Line
  numbers match the original file.

On 2026-12-10, 310 tests ran inside Durable Objects and 105 stayed
native-only:
- 42: file Backups and restore (until Snapshots, ADR 0020);
- 38: upgrades from older file versions (an Account's database starts at the
  current schema);
- 17: exports written to files;
- 4: the AI access file;
- 2: the clock moving between two writes (a Durable Object's clock stands
  still during one request);
- 2: several writers at once.

The 71 unit tests inside `src/` stay native:
- 51 touch no storage;
- 20 test private storage helpers on files, including the native seam's own
  nested transactions.

This run is known to catch a broken backend:
- with a rehearsal that commits, 14 or more tests fail;
- with the deferred-key check taken out (Step 0 rule 1),
  `storage_seam::a_write_that_leaves_a_deferred_key_broken_is_refused_and_undone`
  fails.
