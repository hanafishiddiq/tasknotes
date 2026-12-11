# 01: Core on Cloudflare

**What to build:** Make `tasknotes-core` run as each Account's database inside a Cloudflare Durable Object with SQLite storage, with the rusqlite backend kept, and expose it through a Worker. The Worker takes command envelopes and streams a change feed over WebSocket. Images move to R2, and Backups become Snapshots. This is the online half of "Database Online" (spec: Architecture, Images and Snapshots; ADR 0015, 0016, 0020). Nothing is deployed to `tasknotes.adamaja.store` in this ticket; everything runs in `wrangler dev` / Miniflare and, for the go/no-go step, in a throwaway Durable Object on the owner's Cloudflare account with synthetic data only.

**Blocked by:** None

**Status:** ready-for-agent. Step 0 is done with a **go** verdict, which the owner accepted on 2026-12-09 together with its five design rules ("Yes, go on to step 1").

**Implementation:** in progress (Step 0, the storage seam with the full suite on the Durable Object, migrations, commands and feed, the Worker API with its panic guard, the time zone, images in R2, Snapshots, audit `web`, the 5,000-Task numbers and the documentation done; the owner's review is what remains)

## Step 0: go/no-go (stop and report before step 1)

Build the smallest Worker in Rust (workers-rs) that opens a SQLite-backed Durable Object and proves three things:
- [x] `transactionSync` called from Rust (hand-written wasm-bindgen extern over `Storage::as_raw()`) commits on success and rolls back on error, including after a failed statement in the middle.
- [x] FTS5 with `tokenize='unicode61 remove_diacritics 2'` creates, indexes and matches a prefix query with an accent ("cafe" finds "café"), and `snippet()` works.
- [x] A schema copied from the core's v28 migrations is accepted statement by statement, with every refused statement listed. Also checked against 100 parameters, 5 compound SELECTs and 50-byte LIKE patterns: the heaviest list query (custom order with Also In), every `IN (…)` list (`notes.rs`, `also_in.rs` and `subtasks.rs`, which chunk by 500 today, and the unchunked tag list in `organization.rs`), the `LIKE '%' || ? || '%'` search in `removed.rs`, and a `WITH RECURSIVE` tree walk. Each that does not fit is listed with its fix (smaller chunks, a different match).

Write the results to the ticket's Comments with the evidence (commands, output). **Any failure: stop, report to the owner with the VPS fallback (ADR 0015), and wait.**

## Acceptance criteria

- [x] **Storage seam.** A `Db` seam in the core with two backends: rusqlite (native, unchanged behaviour) and Durable Object `SqlStorage` (wasm32). No module outside the backends names rusqlite or `SqlStorage`. The full existing core suite passes on rusqlite, and runs green against the Durable Object backend through a Miniflare harness. Tests that only exist for file backups are marked native-only, with a reason.
- [x] **Migrations.** The version lives in a `schema_meta` table on both backends. A v28 database opened by the new core upgrades without changing any row, as with every earlier migration.
- [x] **Commands and feed.** (The Restore hook is ready; the Snapshot restore calls it when Snapshots land.)
  - A command envelope `{command, args, read_revision, client_change_id}` runs one core write in one transaction.
  - The applied change appends its changed rows to a change feed with a gap-free sequence number.
  - A repeated `client_change_id` is answered from the first result, never applied twice.
  - The feed is kept 30 days. A reader further behind, and every reader after a Restore, gets a `resync` event; CLI and MCP keep answering `database_restored`.
- [x] **Worker API.**
  - `POST /v1/db/<id>/commands` and paged reads.
  - A hibernating WebSocket at `/v1/db/<id>/feed?after=<seq>` that resumes exactly after the given sequence.
  - Auth is a stub here; Ticket 02 replaces it.
- [x] **Time zone.** Each database stores an IANA time zone. Calendar-day logic in the core (daily Snapshot, Pomodoro today) uses it on both backends. The non-Unix UTC fallback in `calendar.rs` is gone. Overdue marks stay in the window (`src/lib/deadlines.ts`).
- [x] **Images.**
  - Bytes go to R2 at `accounts/<account>/images/<id>`, and metadata rows stay in the database.
  - The ADR 0012 checks hold: first bytes, 10 MB, no SVG, audited, never deleted.
  - Export still embeds or writes the bytes.
- [x] **Snapshots.**
  - Daily (7/4/3), Manual (10 newest) and Pre-restore (never pruned) Snapshots go to R2.
  - A Snapshot can also be made from a rusqlite database (the pre-Account move in Ticket 03 uses it) and restored into an empty Account byte for byte, revisions kept.
  - Restore keeps the glossary's Restore rules: Audit Entries since the Snapshot kept, Exclude from AI as now, decided Bulk Changes decided, new revisions.
  - A test restores a synthetic Account and compares it with the original.
- [x] **Audit.** Audit Entries carry the Account id, and Audit Entries and Bulk Changes accept the `web` interface: a migration rebuilds the CHECK constraints in `audit.rs` (`interface`) and `bulk.rs` (`requested_by`, both constraints).
- [x] **Evidence.**
  - Measured on a synthetic 5,000-Task Account in `wrangler dev`: a command round trip and a page read, with the numbers recorded.
  - `wasm-opt` size of the Worker recorded against the Workers size limit.
- [x] **Documentation.** ADR 0015/0016/0020 get an "Implementation" note, and README gets a section on the Worker.

## Comments

### 2026-12-09 · Step 0 go/no-go: **GO**, with five design rules

All three questions pass in a real Durable Object. Every check ran twice with the same probe: in `wrangler dev` (Miniflare) and in a throwaway Worker on the owner's Cloudflare account (Wrangler was already signed in to it), which was deleted after the run. Local and remote results match line for line; the only difference is Miniflare's own `__miniflare_do_name` table. Synthetic data only.

The probe, how the core's SQL was captured, and the full output of both runs: `.scratch/tasknotes-batch-6/spike-01-go-no-go/` (`README.md`, `evidence/local.md`, `evidence/remote.md`, and the `.json` files next to them).

**How the core's SQL was captured.** A copy of the core outside the repo got a `trace_v2` hook in `open_connection` (`spike-01-go-no-go/trace/`). Three runs were traced:
- opening an empty file, which gives the migration chain from v0 to v28 in order (207 statements);
- the whole core test suite (all tests pass, 461 distinct statements);
- the widest reads: 16 search words with every filter, under every sort and view, plus Removed and Note search.

Each statement's bound-parameter count was read from a native `prepare` on a v28 file. Every statement then went through workers-rs `SqlStorage::exec` inside the Durable Object.

**Commands**
```bash
SPIKE_TRACE=… cargo run --example fresh -- mig.db            # migration chain
SPIKE_TRACE=… cargo test                                     # every statement the suite runs
SPIKE_TRACE=… cargo run --example worst -- worst.db           # widest reads
python3 -I gen_fixtures.py … fixtures                         # fixtures and native answers
npx wrangler dev --port 8787 --ip 127.0.0.1 && SPIKE_TARGET=local node drive.mjs
npx wrangler deploy && npx wrangler secret put SPIKE_TOKEN && SPIKE_TARGET=remote node drive.mjs
npx wrangler deploy -c <teardown with deleted_classes = ["Probe"]> && npx wrangler delete --name tasknotes-do-go-no-go
```

#### 1. `transactionSync` from Rust: works

The binding is a wasm-bindgen extern on the raw storage object. It takes a **stack closure** (`&mut dyn FnMut() -> Result<JsValue, JsValue>`), so the body can borrow the core's state. JavaScript holds the closure only for the length of the call.

| Scenario | Result (remote) |
|---|---|
| Body returns Ok | committed, 2 rows |
| Body returns Err | rolled back, 0 rows, the Err comes back to Rust |
| A failed statement in the middle (duplicate key), propagated with `?` | rolled back, 0 rows |
| A failed statement in the middle, handled by the body | the rest commits (2 rows); the failed statement left nothing |
| DDL (`CREATE TABLE`, `ALTER TABLE`), then Err | both undone |
| Nested `transactionSync`, inner one fails and is handled | the inner rows are undone, the outer rows commit (savepoint behaviour) |
| The whole migration chain (122 statements, FTS5 tables and triggers included) in one call | `Ok(())` |
| Foreign keys | on (`PRAGMA foreign_keys` = 1), an orphan insert is refused, `PRAGMA defer_foreign_keys = 1` lets the Tag-rename pattern of `organization.rs` commit |

**Rule 1 (deferred foreign keys).** A deferred foreign-key violation still present when the body returns Ok is **not** caught by `transactionSync`. It surfaces at the request's implicit commit, and then:
- the Durable Object resets ("Durable Object was reset and rolled back to its last known good state … FOREIGN KEY constraint failed");
- the request answers HTTP 500;
- every write of the request is gone, even the tables it created before.

`PRAGMA foreign_key_check` is allowed and finds the violation, so a body that runs it and returns Err rolls back cleanly. The Durable Object backend must therefore run `foreign_key_check` before committing any transaction that deferred foreign keys (today only the Tag rename).

#### 2. FTS5 `unicode61 remove_diacritics 2`: works, same answers as native SQLite

| Query | Result |
|---|---|
| `"cafe"*`, `"CAFÉ"*` and `"caf"*` | find "Café rapat pagi" and "Cafeteria budget" |
| `"creme"* "brulee"*` | finds "Crème brûlée resep" |
| `"angstrom"*` | finds "ÅNGSTRÖM unit" |
| `notes.rs`'s own `snippet(notes_fts, 0, char(2), char(3), '…', 12)` | the same bytes as native, accents and markers included |

The external-content `notes_fts` and its triggers work. All 10 checks with synthetic rows answered the same as native SQLite, the 2 `WITH RECURSIVE` tree walks and the traced Custom Order query with Also In included.

#### 3. Schema and queries against the limits: fit, with four fixes

**Migration chain** (207 statements): 122 accepted, 85 refused, all of them expected by ADR 0015:
- 54 `BEGIN`/`COMMIT`: use `transactionSync`.
- 31 `PRAGMA user_version` (read and set) and `journal_mode='WAL'`: not authorized; the version moves to `schema_meta`.

The schema the chain leaves is identical to the native v28 file: 59 of 59 objects, same SQL text. The 59 final `CREATE` statements on an empty object are all accepted, including the table rebuild in v24 (`CREATE … _v24`, `DROP`, `ALTER … RENAME`).

**Every statement the core runs** (476 distinct):
- **DDL:** 105 of 105 accepted.
- **Queries and writes:** 328, with the text "1" bound to every parameter.
  - 298 ran.
  - 22 stopped at a CHECK or foreign-key constraint, which means they compiled.
  - 4 were refused for too many parameters.
  - 9 hit "no such table": `backup.rs`'s attached `live.*` tables and the mid-migration `pomodoro_sessions_v24`.
- **Pragmas:** only `foreign_keys` and `defer_foreign_keys` are allowed. `user_version`, `journal_mode` and `query_only` are not authorized, so they belong in the rusqlite backend only.
- **Files:** `ATTACH`, `DETACH` and `VACUUM INTO` are refused. They belong to `backup.rs`, which Snapshots replace (ADR 0020).
- **Transaction control:** `BEGIN` and `COMMIT` are refused, as in the chain.

**Named limit checks**

| Check | Durable Object | Fix in step 1 |
|---|---|---|
| `organization.rs` `hydrate_tags`, unchunked | 100 ok, **101 refused**. A page of 100 Tasks plus one reaches 101 in the test suite. | **Rule 2:** chunk at most 100 ids per statement, counting every other bound value |
| `subtasks.rs` counts, chunks of 500 | 100 ok, **101 and 500 refused** | Rule 2 |
| `also_in.rs` `hydrate_also_in`, chunks of 500 | 100 ok, **101 and 500 refused** | Rule 2 |
| `notes.rs` snippets: 1 MATCH term + a page of up to 100 rowids | 100 ok, **101 refused** | Rule 2 (99 rowids per statement) |
| Compound SELECT | 5 terms ok, 6 refused. The widest in the core (Removed, 4 terms) and all 116 traced `WITH RECURSIVE` statements are accepted. | none |
| Widest Task list (16 words, every filter) | 21 parameters, ok | none |
| Removed search, 16 words | 33 parameters, ok | none |
| Custom Order with Also In | ok, same rows as native | none |
| `removed.rs` `LIKE '%' \|\| ? \|\| '%'` | a 48-byte word is ok; **49 ASCII bytes, 25 × é, and a 100-character word are refused** ("LIKE or GLOB pattern too complex"). List and Note Folder names hold up to 100 characters, so a real search can reach this. | **Rule 3:** `instr(lower(name), lower(?)) > 0`, proven with a 99-character word. It folds ASCII case like LIKE does, and the word holds only letters and digits, so no wildcard meaning is lost. |

#### Two more findings

**Rule 4 (integers bind as REAL).** workerd binds every JavaScript number as REAL:
- `SqlStorageValue::Integer(7)` reads back as `typeof` real, `'7.0'` as text, and `7/2 = 3.5`;
- a BigInt is refused ("Cannot convert a BigInt value to a number");
- `CAST(?1 AS INTEGER)` gives a real integer.

Today this changes nothing the core can see:
- every bound integer lands in an INTEGER column, which converts it back;
- or it is compared, or used as a LIMIT;
- the only columns without a type are FTS internals.

The core's SQL also does no arithmetic or concatenation on a bound integer; a scan of every traced statement found none. Still, the Durable Object backend wraps each integer parameter as `CAST(?N AS INTEGER)`, so a future query cannot silently drift.

**Rule 5 (a panic hangs the request).** A Rust panic inside `transactionSync`:
- rolls the write back;
- leaves the request without an answer (the client gave up after 30 s);
- leaves the same object and other objects answering normally on the next request.

The core must return errors on the Durable Object path, never panic. The Worker answers a command with an error, never with a hang.

**Sizes (probe only, not the core):** 353 KB of wasm after `wasm-opt`, 101 KB gzipped; upload 390 KiB, 107 KiB gzipped; Worker startup 6 ms. The full core's size is measured in step 1 (Acceptance: Evidence).

**Cleanup.**
- The remote Worker was redeployed with a `deleted_classes = ["Probe"]` migration, which removes its Durable Objects, then deleted.
- `wrangler deployments list` then answers "This Worker does not exist on your account".
- One request in the first remote run got 403 right after `wrangler secret put`, probably while the new version was still rolling out. The rerun was clean, and its output is the one recorded.

**Verdict: go.** Nothing found needs the VPS fallback. Step 1 builds the `Db` seam with rules 1–5 in the Durable Object backend and in the four chunk and LIKE sites, each with a test.

### 2026-12-09 · Step 1: the storage seam, and the core running inside a Durable Object

The owner accepted the GO verdict and its five rules on 2026-12-09 ("Yes, go on to step 1").

**Done.** Commits `9123fc8`, `6ff9cb9`, `f2cbd5c` and the harness commit after them, on `feat/batch6-01-go-no-go`.
- **The seam.** The `crates/tasknotes-core/src/db/` module has a native backend (rusqlite) and a Durable Object backend (`durable.rs`, its own wasm-bindgen bindings to `ctx.storage.sql.exec` and `transactionSync`, no workers-rs in the core). Only `src/db/` names rusqlite. The core builds for `wasm32-unknown-unknown` with no errors or warnings.
- **Closure-form writes.** All 49 write sites now go through `TaskStore::write` (commit on `Ok`) or `TaskStore::rehearse` (always rolled back, for Bulk Change previews).
- **The five rules:**
  1. Deferred keys are checked before commit.
  2. Every `IN` list is chunked at 100.
  3. Removed uses `instr`, not LIKE.
  4. Integers bind as text and are written `CAST(?N AS INTEGER)`.
  5. The storage layer has no unwrap or panic.
- **The limits are on for native connections too** (100 parameters, 5 compound SELECTs, 50-byte LIKE). With them on, the native suite failed at exactly the sites Step 0 predicted, and now passes.
- **Schema v29: `schema_meta`.** A v28 file upgrades without changing any row (`tests/schema_meta.rs`). Test fixtures that fake an older file now drop `schema_meta`, as a real older file has none.
- **Native only, for now:** file Backups and restore, exports written to files, the AI access file and the upgrade lock. ADR 0020 replaces them with R2 and Snapshots.

**Evidence**
```bash
cd crates/tasknotes-core
cargo test                                   # 463 passed, 0 failed
cargo test --features conformance            # 464 passed, 0 failed
cargo check --target wasm32-unknown-unknown  # 0 errors, 0 warnings
cd ../tasknotes-do-harness && npm test
# conformance: the Durable Object report matches the native one (19 lines, 196 ms)
```

The conformance scenario (`src/conformance.rs`) runs the same steps on a file and inside a Durable Object in Miniflare:
- the schema (73 objects, version 29);
- integer binding, including 2^53+1;
- a refused stale write that leaves a rejected Audit Entry;
- a Tag respelled under deferred keys;
- 130 Tasks read across 100-parameter chunks;
- accent-folded Task and Note search with snippets;
- subtasks, Also In, and a Bulk Change from MCP that is rehearsed and then approved;
- a write into a Removed List that leaves nothing behind;
- a 53-byte word in Removed.

The two reports must be equal. A mutation check proves the harness can fail: with rule 4 switched off (integers bound as JS numbers), the Durable Object run fails with `column 2 holds real, not integer`. Before the `integers` line was added, that mutation passed unnoticed, because column affinity hides REAL integers. The Worker wasm is 861,575 bytes, 297,069 bytes gzipped (Workers limit: 3 MB compressed on Free, 10 MB on Paid).

**Not done in this step**
- **The full 463-test suite does not run on the Durable Object yet.** The tests open files directly. Running them online needs a store that sends each call through the Worker's command envelope (the next step), so this box stays open.
- The other acceptance items are not started: commands and feed, the Worker API, time zone, images on R2, Snapshots, audit `web`, and the 5,000-Task numbers.

### 2026-12-10 · Commands and the change feed

**Done**, in `crates/tasknotes-core/src/commands.rs` with schema v30. The design is recorded in ADR 0016's Implementation section.
- `TaskStore::run_command(Envelope)` runs one of 46 core writes in one transaction.
  - The core's own writes nest in it as savepoints. A native `Transaction` inside another is now a savepoint, and a command pins one connection for its length.
  - The rows it changed (captured by triggers on the 16 data tables) become one feed entry, numbered with no gaps.
  - The outcome is kept under `client_change_id` for 30 days, so a repeat is answered from it and nothing runs again.
- `feed_after(after, limit)` pages the feed and resumes exactly after `after`. It answers `resync` past the 30 days and to anyone who read before a Restore (`mark_feed_restored`). An envelope read before a Restore is refused with `database_restored`, which is what the CLI and MCP keep answering.

**Decided by the agent** (easy to change; say so if you would rather have it otherwise):
- **`read_revision` is the client's feed sequence**, not an item revision. Item revisions stay in the arguments (`expectedRevision`), as the window sends them now.
- **A refusal by the core is kept and fed like an applied change.** It already writes a rejected Audit Entry, so a repeat answers the same refusal instead of writing a second one. Storage failures are not kept.
- **Changes are captured by triggers**, not written per command, so a new command cannot forget its rows. An image's bytes are left out of feed rows; copies fetch them from R2 (ADR 0020).
- **A command that changed nothing gets no feed entry** (`seq: null`).

**Evidence**
```bash
cd crates/tasknotes-core
cargo test --features conformance     # 483 passed, 0 failed (14 in tests/commands.rs)
cd ../tasknotes-do-harness && npm test
# conformance: the Durable Object report matches the native one (28 lines)
```
- **The conformance scenario now also covers:**
  - a command sent twice;
  - a refused stale change from MCP;
  - a Tag respelled under deferred keys inside a command;
  - an MCP Bulk Change rehearsed and then approved;
  - the whole feed, entry by entry, with each entry's tables;
  - paging, a Restore, and the coverage check.

  Inside the Durable Object every line equals native, so nested `transactionSync`, the triggers, `pragma_table_info` and `json_object` all behave as on a file.
- **Mutation check:** with a Durable Object rehearsal no longer rolled back, the harness fails (`stale_preview`).
- **Size:** the Worker wasm is now 1,295,916 bytes, or 415,128 gzipped (was 297,069). Most of the growth is the JSON readers and writers of the 46 commands' arguments and answers. The Workers limit is 3 MB compressed on Free.

**A step 1 slip, fixed.** Since v29 the core read its version only from `schema_meta`. A file whose `user_version` alone is newer (as an older Tasknotes reads it) was therefore opened instead of refused. CI's `rust (tasknotes-cli)` job caught it on PR #71 (`a_newer_database_is_refused_and_left_untouched`). On a file the version is now the newer of the two, so such a file is refused and left untouched again; `tests/schema_meta.rs` has the case. After step 1 I had checked that the CLI, MCP, e2e and bench crates build, but had not run their tests. This time all of them ran: CLI 71, MCP 55, e2e 8, bench 3, all passing; the Tauri crate checks clean.

**Still open in this ticket:**
- the full test suite on the Durable Object;
- the Worker API (`POST /v1/db/<id>/commands`, paged reads, the feed WebSocket);
- time zone;
- images on R2;
- Snapshots, which call `mark_feed_restored`;
- audit `web`;
- the 5,000-Task numbers;
- README.

### 2026-12-10 · The Worker API

**Done.** The crate `crates/tasknotes-worker` (workers-rs 0.9) has one Durable Object class, `Account`, named by the database id (1–64 letters, digits, `-` or `_`). The Worker only routes: each request builds a `TaskStore` on `ctx.storage` and calls one core function.
- `POST /v1/db/<id>/commands` → `run_command`. A refusal by the core is an outcome with HTTP 200 (it is kept and fed). An envelope the core cannot take answers 400 and changes nothing.
- `GET /v1/db/<id>/rows` lists the tables in the order a copy is built and gives `last_seq`. `GET /v1/db/<id>/rows?table=&after=&limit=` → the new core function `rows_page`. It reads key-order pages (1–500 rows) through each table's key index, and `EXPLAIN QUERY PLAN` shows a SEARCH, not a scan. Two-column keys page by row-value comparison.
- `GET /v1/db/<id>/feed?after=<seq>` is a hibernating WebSocket.
  - The backlog is sent before the upgrade request ends, so no command can come in between. Then `caught_up`, then each new entry after every command that changed something.
  - Each socket keeps its position as an attachment, so it survives hibernation.
  - A reader too far behind, or from before a Restore, gets `resync` and the socket closes. A position past the feed is refused before upgrading.
- **Sign-in stub.** A bearer token equal to the `TASKNOTES_DEV_TOKEN` secret, compared in constant time. A Worker without it, or with one under 32 characters, answers 503 to everything. The interface comes from `X-Tasknotes-Interface` (`desktop` default, `cli`, `mcp`).
- **Exclude from AI.** Rows and the feed carry every Note, so only `desktop` reads them. `cli` and `mcp` get 403 `desktop_only`.
- **Not deployed.** `wrangler.toml` has no route, `workers_dev = false` and `preview_urls = false`. The token lives in a local `.dev.vars`, which is ignored by Git; the tests write a random one and delete it afterwards.

**Evidence (all local, synthetic data):**
- Core: `rows_page` test-first, 2 new tests (pages by key, two-column keys, refused tables, cursors and sizes). The core suite has 486 passing with conformance; CLI 71, MCP 55, e2e 8 and bench 3 pass, and the Tauri crate checks clean. Clippy has 0 errors on native, all-features and wasm32; fmt has 0 diffs.
- Worker: `npm test` runs 8 tests against `wrangler dev`, all passing: sign-in, unknown addresses, run once and replay, refusals and bad envelopes, paging, `desktop_only`, the feed backlog then live entries, resuming exactly after `after`, and two sockets each getting every entry once.
- **Mutation check:** with the send after a command taken out, 2 of the 8 fail (the live feed and the two-socket test).
- The DO harness still matches native (28 lines).
- Worker wasm: 1,438,868 bytes, or 472,958 gzipped.
- CI: a new `worker` job (ubuntu, wasm32 target, `worker-build` 0.9.0) runs the native conformance test, wasm clippy and fmt for the core, the harness and the Worker, then both `npm test`s.

**Panic probe (a temporary route, removed after).** A `panic!` inside `transactionSync` gave no answer: the request hung until the client gave up after 30 s. The next command on the same database was applied normally, and the data was intact: the earlier row was kept, and the feed went on at seq 2. So a panic loses that one request but not the database: the worker-build shim resets the wasm instance. The Step 0 rule 5 guard, which answers 500 even after a panic, is still open. Two ways to close it: `worker-build --panic-unwind`, which needs nightly Rust, or a JS wrapper that catches the critical error. Both are for the hardening step.

**Still open in this ticket:**
- the full test suite on the Durable Object;
- the panic guard;
- time zone;
- images on R2;
- Snapshots, which call `mark_feed_restored`;
- audit `web`;
- the 5,000-Task numbers;
- ADR 0020 note.

### 2026-12-10 · The full suite inside Durable Objects

**Done.** The core's integration tests now run in two places: natively on files, and inside Durable Objects in Miniflare, each test in a fresh object with an empty database.
- **One way to open a test database.** `crates/tasknotes-core/tests/support` gives every test `TestDb`, `open`, `open_as` and `sql`. On a file that is a temporary folder; in a Durable Object it is the object's own storage. Direct SQL goes through the core's seam (`tasknotes_core::db::Connection`), not rusqlite, so it works on both. All 40 test files moved onto it.
- **The harness.** `crates/tasknotes-do-harness/build.rs` copies each test file with `syn`, keeping every line in place, so a failure points at the original line. It also builds a list of the tests. `run-tests.mjs` runs each test in its own Durable Object. A panic stops the wasm instance without answering, so the harness logs `TEST-PANIC` with the message, and the runner reads it. `npm test` runs the conformance scenario, then the suite.
- **Native only, 105 tests,** each marked `#[cfg(not(target_arch = "wasm32"))]` with a reason:
  - 42 for file Backups and restore, until Snapshots (ADR 0020);
  - 38 for upgrades of older file versions: an Account's database starts at the current schema;
  - 17 for exports written to files;
  - 4 for the AI access file;
  - 2 that need the clock to move between two writes: a Durable Object's clock stands still while one request runs, and online each write is a request of its own;
  - 2 with several writers at once.

  This goes beyond the acceptance line, which names only file Backups. Every other group exists only for files today.
- **Unit tests inside `src/`** (71) stay native. 51 touch no storage. 20 test private storage helpers on files, including the native seam's own nested transactions.
- **Seam change.** The native `Connection` gains `write_transaction`, the same call as on a Durable Object, so one test takes the online write path on both.

**Evidence (all local, synthetic data):**
- Inside Durable Objects: 310 passed, 0 failed (34 s), 105 native-only. Natively the core passes 487 tests with conformance. CLI 71, MCP 55, e2e 8 and bench 3 pass, and the Tauri crate checks clean. Clippy has 0 errors on native, all-features and wasm32, for the core, the Worker and the harness; fmt has 0 diffs. The conformance scenario still matches (28 lines), and the Worker API passes 8 of 8.
- **The first run found no bug in the core:** 307 passed, 4 failed, and all 4 were test-environment gaps. `SystemTime::now`, `sleep` and threads do not exist in wasm. One test now takes its time from the feed; the other three are marked native-only with their reasons. One upgrade-marked test only read the version, and now reads `schema_meta`, so it runs online too.
- **Mutation checks:**
  - With a rehearsal that commits, 14 or more tests fail inside Durable Objects.
  - With the deferred-key check removed (Step 0 rule 1), the whole suite first still passed: no test reached that path online. The new test `storage_seam::a_write_that_leaves_a_deferred_key_broken_is_refused_and_undone` closes the gap, and it fails under that mutation.
- **Failures read clearly:** a deliberately failing assertion was reported in 145 ms, with its message and its original line (117), and the next tests still ran.

**Still open in this ticket:**
- the panic guard;
- time zone;
- images on R2;
- Snapshots, which call `mark_feed_restored`;
- audit `web`;
- the 5,000-Task numbers;
- ADR 0020 note.

### 2026-12-10 · Panic guard and time zone

**Panic guard (Step 0 rule 5).**
- **The problem.** A panic inside the core is a wasm trap. The trap ends every request in flight on that instance, and the caller got no answer until the runtime's own timeout (30 s in `wrangler dev`).
- **The guard.** `crates/tasknotes-worker/src/entry.mjs` is now the Worker's entry. It wraps the Rust Worker and the `Account` class and races each request against the instance's `error` event for a `WebAssembly.RuntimeError`. When the event fires, the request answers `500 {"ok": false, "error": {"code": "internal", "message": "Something went wrong; nothing was saved"}}`. The Response is built inside the request's own context; built from the event, it was refused ("Cannot perform I/O on behalf of a different request").
- **Nothing is saved.** The interrupted transaction never commits, and worker-build's shim gives the next request a fresh instance.
- **Test.** A `panic-probe` cargo feature, built only for the tests, adds `POST …/panic`. It writes inside a transaction, then panics. The new Worker test checks four things: the 500 arrives in under 5 s (about 0.09 s measured), `last_seq` is unchanged, the next command on the same database works, and another database works.
- **Mutation.** With `main` pointed back at `build/index.js` (no guard), that test fails on its 10 s timeout.

**Time zone.**
- **Stored.** Schema v31 adds `account_settings` (one row: `time_zone`, `revision`, `updated_at`), fed like any data row.
- **Read.** `calendar::TimeZone::named` reads the zone from a time-zone database bundled into the core (`jiff`, `tzdb-bundle-always`), so every host gives the same day. `localtime_r` and the non-Unix UTC fallback are gone. A file starts in the Mac's own zone (`jiff`'s `tz-system`, native only); a Durable Object starts in UTC until Ticket 02 sets it from the signing-in device.
- **Used.** Daily Backups and the Pomodoro history read their days from the Account's zone. Sessions keep their own UTC offset; only one stored before schema v23 (no offset) falls on the Account's zone. CLI, MCP and the window lost their `TimeZone::Local` argument. What the device itself shows still uses the device's zone: a running session's offset and an export's file name.
- **Set.** `set_time_zone` is a command, desktop only, with a revision check, and takes only a known IANA name in its exact spelling.
- **Desktop.** The app gives the Account its Mac's zone whenever the two differ, at each backup check, so a file's days still follow the Mac as before.
- **Behaviour change, noted.** The CLI and MCP no longer read the process's `TZ` for sessions without an offset. They read the Account's zone, which the desktop keeps equal to the Mac's. Two CLI tests that set `TZ` now set the Account's zone instead. The daylight-saving test now uses a real IANA case: America/Goose_Bay on 2005-10-30, when the clock went back from 00:01 to 23:01 of the day before.
- **Tests.** `tests/time_zone.rs` has 7 tests, 6 of which run on both backends. `schema_meta.rs` adds an upgrade from v30. The conformance expectation now records v31 and 17 fed tables.
- **Cost.** The Worker's wasm grew from 1,438,868 to 1,745,746 bytes (578,910 gzipped).

**Evidence (all local, synthetic data):** core 494 natively, with conformance; CLI 71, MCP 55, e2e 8, bench 3; Tauri crate 92 tests. Inside Durable Objects: 316 passed, 0 failed, 107 native-only; the conformance report still matches (28 lines). Worker API 9 of 9. Clippy has 0 errors on native and wasm32 (the Worker with and without `panic-probe`); fmt has 0 diffs.

**A flaky test, fixed.** One full run inside Durable Objects failed `sort_across_status::newest_keeps_the_three_groups`; alone it passed 6 times out of 6. Its six Tasks were made back to back, and two made within one millisecond tie on `created_at` and fall back to their random ids. The fixture now gives each Task its own `created_at`, a second apart. CI then failed `difficulty::filtering_by_difficulty_keeps_only_that_level` the same way, and more than 30 test files order Tasks by when they were made. So the harness now fixes the cause instead: while a test runs, `Date.now()` never answers the same millisecond twice (the real time, or one past its last answer). This matches the real Worker, where each write is its own request and time moves between them. Three full runs after that: 316 passed, 0 failed, each time. The same tie can still happen to a person who makes two Tasks within one millisecond (Newest then orders them by id); that is unchanged and outside this ticket.

**Still open in this ticket:** audit `web`, the 5,000-Task numbers and the ADR 0015/0016 notes; done on 2026-12-11, below.

### 2026-12-10 · Images in R2 and Snapshots

**Images (schema v32).**
- **Rows.** `task_images` keeps `size` and `sha256` for every image, and `bytes` may now be NULL: on a Durable Object they always are, since the bytes live in R2 at `accounts/<account>/images/<id>`. A file keeps its bytes as before. The v32 migration computes size and digest for the images a file already holds, one at a time, and changes no other row.
- **Upload.** `POST /v1/db/<id>/images?task=&id=&client_change_id=&read_revision=` takes the bytes. The Worker runs the ADR 0012 checks (`StoredImage::of`: first bytes, 10 MB, the four kinds, so no SVG), stores the bytes, then records the image with `run_stored_image`. That is the command `add_stored_task_image`: audited, fed, answered once per `client_change_id`, refused for a Removed Task. Bytes that no row names afterwards (a refusal, or a repeat that kept another id) are taken out of R2 again. Nothing else deletes an image. A second upload of an id already on its way answers `409 image_busy`.
- **Read.** `GET …/images/<image>` answers the bytes with their type, `nosniff`, and a long private cache: an image never changes. Desktop only.
- **Export.** `export_json` takes the image bytes from a provider. The Worker's `GET …/export.json` fills it from R2, and reads again when an image arrives in the meantime. The JSON still embeds every image in Base64.

**Snapshots (`snapshot.rs`).**
- **What one is.** A JSON dump of every fed table except `account_settings`. Each row is written as the feed writes it (every column but image bytes), in key order, in one read transaction, together with the list of images. The Worker keeps it in R2 at `accounts/<account>/snapshots/<id>.json`. The id is `<taken_at>-<kind>-<uuid>`, so ids sort by time.
- **Retention.** `to_prune` keeps Daily ones under 7/4/3 on the Account's calendar (`backup::retained`, shared with file Backups) and the 10 newest Manual ones, and never prunes Pre-restore ones. A Daily one is taken before the first change of each day on the Account's calendar (`daily_due`). A day without changes has nothing new to keep.
- **Load into an empty Account.** `load_snapshot_into_empty` inserts every row exactly, in one transaction, with foreign keys checked at commit. Search indexes refill through their triggers, and every copy rebuilds. An Account that holds anything answers `account_not_empty`. On the Worker, `POST …/import` loads the Snapshot, then `PUT …/images/<image>` takes each image's bytes, only when kind, size and SHA-256 match the row (`TaskImage::holds`).
- **Restore.** `restore_snapshot` runs in one write transaction:
  1. It sets the live rows aside in `restore_live_<table>` tables, since a Durable Object cannot attach a second database.
  2. It lifts the append-only triggers for that transaction only.
  3. It replaces every row, innermost Lists and Note Folders first, because `ON DELETE RESTRICT` is never deferred.
  4. It applies the same Restore rules as a file restore. Those rules moved to `restore_rules.rs`, which both restores share: Audit Entries since are kept, a Note private now stays private, a decided Bulk Change stays decided, and every row gets a new revision.
  5. It records the restore, sets a new database epoch and marks the feed restored. Then it puts the triggers back and drops the staging tables.

  A Snapshot of another format or schema, or with other tables, is refused (`snapshot_not_usable`) before any row moves. A broken one rolls back with the live data untouched. On the Worker, `POST …/snapshots/<id>/restore` first keeps a Pre-restore Snapshot, and refuses changes with `503 restoring` while it runs. Every feed socket then gets `resync`. The desktop and CLI may restore; MCP may not.
- **Routes.** `GET …/snapshots` lists, `POST` takes a Manual one, and `GET …/snapshots/<id>` downloads one. All are desktop only.

**From a file to a Durable Object, byte for byte.** `examples/synthetic_snapshot.rs` builds a small synthetic database on a file (rusqlite) and prints its Snapshot with the image bytes. The Worker test imports it into an empty Account, gives the image's bytes, then takes a Snapshot inside the Durable Object. The two Snapshots' tables have the same JSON, character for character.

**Tests.**
- `tests/snapshots.rs` has 10 tests: load byte for byte, restore and the glossary's rules, the feed and stale changes, private Notes and Bulk Changes, who may restore, a broken Snapshot, retention, the daily due check, ids, and image bytes. 9 of them run on both backends.
- `tests/stored_images.rs` has 6 tests.
- `schema_meta.rs` covers the v32 upgrade.
- The Worker API has 5 new tests: images, export, Daily, Restore, and the import from a file.

**Evidence (all local, synthetic data):** core 511 natively, with conformance (recorded again for v32). Inside Durable Objects: 331 passed, 0 failed, 109 native-only; the conformance report matches (28 lines). Worker API 14 of 14. CLI 71, MCP 55, e2e 8, bench 3; Tauri crate 92 tests. Clippy has 0 errors on native and wasm32; fmt has 0 diffs. The Worker's wasm is now 2,003,280 bytes (661,826 gzipped), up from 1,745,746.

**Not proven by a test.** The Worker deletes the orphan bytes of a refused upload from R2. The test sees only that no row names them (`404`), not the R2 object itself.

### 2026-12-11 · Audit `web`, the 5,000-Task numbers, documentation

**Audit (schema v33).**
- **`web`.** `Interface::Web` is the website. `Interface::is_persons_own` (desktop and web) replaces the four places that asked "is this the desktop?": private Notes, approving Bulk Changes, emptying a List or folder without approval, and `require_desktop`. It also decides which interface a Bulk Change is applied for. The website may restore.
- **The rebuild.** The CHECKs of `audit_entries` (`interface` and `requested_by`) and `bulk_requests` (`requested_by`) now accept `web`. SQLite cannot change a CHECK in place, so `rebuild_with` rebuilds each table from its own stored definition, with exactly the expected text replaced. It keeps every row (append numbers included) and recreates the table's indexes and triggers (append-only, feed) from their own SQL. A definition that already holds the new text keeps it, and one that holds neither the old nor the new text is refused.
- **The Account.** `audit_entries.account_id` names the Account that acted. It is set through `TaskStore::acting_account(id)` (1–64 letters, digits, `-`, `_`) and is NULL on a file used without an Account. Restores and carried-over entries keep it. The Worker names the database's own Account until Ticket 02, and accepts `X-Tasknotes-Interface: web`, which reads rows, the feed and Snapshots like `desktop`.
- **Tests.**
  - `tests/audit_web.rs` (3 tests, both backends): the website's rights, the acting Account (also on a refusal), and a restore by the website.
  - `schema_meta.rs` upgrades a v32 file with Audit Entries and a pending Bulk Change. The v32 constraint refuses `web` before the upgrade. After it, every row and append number is unchanged, the website approves, and the append-only and feed triggers are back.
  - The Worker test checks `interface` and `account_id` in the fed rows.
  - The older-Backup fixture in `backup_restore.rs` now also drops `account_id`, as it already dropped `requested_by`.

**The 5,000-Task numbers** (`npm run bench`, `wrangler dev` on the owner's Mac, Miniflare, release build, synthetic data, HTTP over loopback):

| Measure | Result |
|---|---|
| Filling 5,000 Tasks through commands | 26 s, 5.2 ms a command |
| `create_task` on the full Account (200) | median 5.0 ms, p95 7.6 ms, max 19 ms |
| `change_task` on an older Task (200) | median 5.1 ms, p95 9.2 ms, max 14.1 ms |
| A page of 100 rows anywhere in `tasks` (100) | median 3.9 ms, p95 8.6 ms, max 14.6 ms |
| Every Task row, in pages of 500 (5,200 rows) | 71 ms |
| A Manual Snapshot, into R2 | 67 ms, 3,852,391 bytes |
| Restoring it | 279 ms |

These numbers leave out the network and the real Durable Object host. A device far from Cloudflare adds its own round trip to each command; the ADR 0016 budget is met by answering from the Device Copy, not by this round trip.

**Size.** worker-build's wasm is 2,008,310 bytes, 663,505 gzipped. With `wasm-opt -Oz` (binaryen 133, the one worker-build downloads) it is 1,595,292 bytes, 613,139 gzipped. The Workers limit is 3 MB gzipped on the free plan and 10 MB on paid plans.

**Documentation.**
- ADR 0015: "Images, Snapshots and the website's interface".
- ADR 0016: the Account's settings are fed, images are recorded by command, and Snapshot restores mark the feed.
- ADR 0020: its Implementation note.
- README: the routes, `web`, the bench.

**Evidence (all local, synthetic data):** core 516 natively, with conformance (recorded again for v33). Inside Durable Objects: 334 passed, 0 failed, 110 native-only; the conformance report matches (28 lines). Worker API 15 of 15. CLI 71, MCP 55, e2e 8, bench 3; Tauri crate 92 tests. Clippy has 0 errors on native and wasm32 (the Worker with and without `panic-probe`); fmt has 0 diffs.

**CI fix: the Worker job hung.** On `83d4190` and `35686e0` every Worker test passed on CI, but the step then ran until GitHub cancelled it after 6 hours. The tests stopped `wrangler dev` by signalling `npx`, which on Linux does not pass the signal on: `wrangler` and `workerd` kept running, and their open pipes kept the test process alive. On the Mac the same stop worked, so it went unseen locally. Fixes:
- The two Worker scripts and the two harness scripts now start `wrangler dev` in its own process group, stop the whole group and release its pipes (`stopDev`). After a local run, no `wrangler` or `workerd` process is left.
- The `worker` job has `timeout-minutes: 30`.

### 2026-12-11 · Owner's decisions on the review

The owner accepted the three recommendations ("ya, ikut rekomendasi saja"):
1. The website (`web`) has the Mac app's rights: private Notes, deciding Bulk Changes, Restore.
2. A Daily Snapshot is taken only on a day with changes, so the 7 daily ones may span more than 7 calendar days.
3. A Snapshot is stored as JSON, the same format the pre-Account move (Ticket 03) uses.

Merging #70 and then #71 into `main` still waits for the owner's own "ya", after `/code-review` and a green CI.

### 2026-12-11 · `/code-review` (Standards and Spec), and what changed

Fixed, each with a test that failed first:
- **AI could read every row.** In the core, `rows_page` and `feed_after` did not check who was asking; only the Worker refused AI. Both are now limited to the person's own windows in the core, so the CLI and MCP get `desktop_only` even without the Worker.
- **AI could add images.** Adding an image (the native one and `add_stored_task_image`) is now refused to the CLI and MCP, following ADR 0012: they keep references only.
- **A restore could undo a decision made on the website.** A restore read Bulk Change decisions only from the desktop's Audit Entries, so a request decided on the website could come back as waiting. It now reads them from both of the person's own interfaces.
- **A file restore set the feed back.** Restoring a Backup file brought back the Backup's own feed. The sequence went backwards and no reader was told to rebuild. The live feed and answered changes are now kept, and a `restore` entry tells every reader to rebuild, as after a Snapshot restore.
- **The feed stopped after a change from AI.** Moving the rows and feed check into the core showed that the Worker read the feed for the open sockets as whoever sent the change. After an MCP change, those sockets would have closed. The sockets belong to the person's own windows, so the Worker now reads the feed as them (`feed_reader`). The Worker's feed test caught this.
- **A refused restore still kept a Pre-restore Snapshot.** The Worker now checks that the Snapshot can be restored (`check_restorable`) before keeping one, so a refused restore leaves none behind.
- **Small fixes.** Four migrations wrote `schema_meta` twice. `require_desktop` is now `require_persons_own`, since `web` passes it too. One comment said 500 where the code answers 503.

Recorded, not changed now:
- **Older Snapshots after a schema change.** These are recorded in ADR 0020 under "Not yet": the next schema change must bring Snapshots forward.
- **Pomodoro "today".** It still groups sessions by the device's offset at the start of each session, with the Account's zone only as a fallback. On the Mac the two are the same. The phone ticket decides this, where they can differ.
- **Routes the review called out of scope:** `POST /import`, `PUT images/<id>` and `GET snapshots/<id>`. They stay, because the acceptance item "loads byte for byte into an empty Account" needs them. Only the person's own devices reach them.
- **Code-shape suggestions, left for later.** These would not change behavior:
  - the Worker's repeated R2 helpers;
  - matching error codes as strings;
  - a module of its own for the fed tables.

### 2026-12-11 · Merge approved

After the review fixes, the owner approved merging PR #71 into `main` ("Ya, merge"), once CI is green. Nothing is deployed by the merge; the owner's real database is untouched until a separately approved install.

