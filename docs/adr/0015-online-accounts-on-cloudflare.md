# Tasknotes is online: one database per Account, on Cloudflare

Status: accepted (2026-12-09, batch 6 design, owner decisions Q1, Q2, Q5, Q6, Q8); being built in Ticket 01 (see Implementation).

Until batch 6, Tasknotes was local-only: one person, no account, no cloud and no network listener (v1 spec "Out of scope", `docs/planning/DECISIONS.md`, PRODUCT.md "Offline, no account, no cloud in v1", AGENTS.md "Do not silently introduce … cloud sync, or network exposure"). The owner asked for a Database Online per account, a website, a Windows version and assigning Tasks to people. This ADR records that conflict with those invariants and the owner's explicit approval of the change.

## Decision

- **Accounts.** Every person signs in with Google (ADR 0017), and each Account's data is its own SQLite database, held by one Cloudflare Durable Object with SQLite storage. That database is the record (owner Q2: online-first). The Mac app, the Windows app, the website, the CLI and MCP all read and write it through the server. The owner wants Tasknotes usable by anyone who signs up, without an official launch yet (Q1).
- **Always an Account.** There is no local-only mode. On first sign-in, the owner's existing local data moves once into their Account, after a Backup, on a day the owner approves (Q6). The old local database is never reused or erased: it stays on the Mac, untouched, as the record of what was moved, and the Device Copy is a new file (ADR 0016). The move itself is a Snapshot upload and Restore, so rows, timestamps, revisions and history arrive exactly as they were (ADR 0020).
- **One core (ADR 0001 kept).** `tasknotes-core` gains a storage seam with two backends: rusqlite (Device Copies, tests, the one-time move) and the Durable Object's `SqlStorage`, with the core compiled to `wasm32-unknown-unknown` inside a Worker. Business rules, revision checks and transactions stay in the core and are never written again in TypeScript or in Worker glue.
- **Host.** Cloudflare Workers, Durable Objects and R2, at `tasknotes.adamaja.store` (Q5, Q8). The owner chose a fully Cloudflare host so that there is no server to maintain.

## Rejected

- **A VPS or the home server running the unchanged core behind Cloudflare Tunnel.** The 2026-12-09 research recommended this because it needs no porting. The owner preferred no server to keep.
- **D1.** Its API is asynchronous and has no interactive transactions, and a row holds at most 2 MB. Every revision-checked write would have to be restructured.
- **Cloudflare Containers.** Their disk is ephemeral, so a SQLite file cannot be the record there.
- **Local-first with full offline sync.** About two to three times the work, plus conflict screens. ADR 0016 keeps the door open.

## What the Durable Object host demands

These facts come from primary sources, checked on 2026-12-09: the SQLite storage API (developers.cloudflare.com/durable-objects/api/sqlite-storage-api/), the Durable Object limits and pricing pages (…/durable-objects/platform/limits/, …/pricing/), the workerd SQLite authorizer (github.com/cloudflare/workerd, `src/workerd/util/sqlite.c++`), workers-rs 0.9.0 on docs.rs, the D1 limits page and the Containers architecture page.

- **Transactions.** `sql.exec` cannot run `BEGIN` or `SAVEPOINT`; transactions go through `transactionSync`. workers-rs 0.9.0 has no binding for it, and a hand-written one is plausible but **unconfirmed**. Ticket 01 therefore opens with a go/no-go check in a real Durable Object: `transactionSync` from Rust, FTS5 with `unicode61 remove_diacritics 2`, and the core's heaviest queries. If the check fails, work stops and the owner chooses again. The fallback is the VPS option above, which reuses everything else.
- **Refused statements.** `PRAGMA user_version`, `journal_mode`, `query_only`, `busy_timeout`, `integrity_check`, `ATTACH`, `VACUUM INTO` and temp tables are all refused. Migrations record their version in a table, and `backup.rs` is replaced by Snapshots (ADR 0020).
- **Limits.** 100 bound parameters, 5 compound SELECTs, 50-byte LIKE patterns and 8 MB rows. The core today binds up to 500 parameters per chunk (`also_in.rs`, `subtasks.rs`), has one unchunked `IN` list (`organization.rs`, tags) and builds `LIKE '%' || ? || '%'` from search words (`removed.rs`). All of them must fit, and images move to R2 (ADR 0020).
- **Integers** pass through JavaScript numbers. Millisecond timestamps, revisions and positions fit within 2^53.
- **Time zone.** A server has no local time zone, so each Account keeps its own IANA time zone, taken from the device that signs in. The core reads calendar days (daily Snapshots, Pomodoro "today") from it. This also ends the non-Unix fallback to UTC in `calendar.rs`. A deadline's overdue mark stays where it is today, worked out by each window (`src/lib/deadlines.ts`) in the device's own zone.

## Consequences

- **Cost.** The Free plan allows 5 GB of Durable Object storage in total, less than ten 1 GB quotas, and change-feed and search-index writes count toward its 100,000 rows written a day. Expect Workers Paid (US$5 a month) once real use grows. It, and R2 beyond 10 GB, need the owner's "ya" before they are bought.
- **Cloudflare account.** The go/no-go check and every deploy use the owner's Cloudflare account, which the owner signs Wrangler in to.
- **Privacy.** There is no end-to-end encryption, because search, rules and AI access run on the server and need plaintext. An Account's data therefore includes Notes marked Exclude from AI, protected at the interfaces as before (ADR 0004, ADR 0018). Cloudflare encrypts data at rest. What the Operator may see is set out in ADR 0017.
- **Invariants.**
  - Superseded for batch 6, by this ADR and ADR 0018: "Offline, no account, no cloud" and "no cloud sync or network exposure".
  - Unchanged: the Removed disposition, revision checks and transactions, one core for every interface, Exclude from AI, and a public repository with synthetic fixtures.
- **Repository.** It stays public. Worker code is public; the Google client secret, session signing keys and the updater key live in Cloudflare and GitHub secrets, never in the repository.
- **Deploys.** Every deploy to `tasknotes.adamaja.store` and every release is production and needs the owner's "ya".

## Implementation

### Step 0 (2026-12-09): go

A throwaway Durable Object confirmed `transactionSync` from Rust, FTS5 with accents, and the v28 schema. It also turned up five rules, which the owner accepted on 2026-12-09. Evidence: Ticket 01 Comments and `.scratch/tasknotes-batch-6/spike-01-go-no-go/`.

### The storage seam (Ticket 01, step 1)

- **One module talks to SQLite.** That module is `crates/tasknotes-core/src/db/`; nothing outside it names rusqlite or the Durable Object. Its interface keeps rusqlite's shape (`Connection`, `Transaction`, `params!`, `Row::get`, `OptionalExtension`), so the domain code reads the same on both backends.
  - **`native.rs`** wraps rusqlite. It serves files: Device Copies, the CLI, MCP, the tests and the one-time move.
  - **`durable.rs`** serves an Account's database online. It has its own wasm-bindgen bindings to `ctx.storage.sql.exec` and `transactionSync`. The core does not depend on workers-rs, and the Worker hands it `ctx.storage` (`TaskStore::on_durable_object`).
- **Writes are closures.** A Durable Object can only run a transaction around a callback, so every change goes through `TaskStore::write(|tx| …)`, which commits on `Ok` and rolls back on `Err`. A Bulk Change preview goes through `TaskStore::rehearse(|tx| …)`, which always rolls back. On a file these are `begin_write` with an IMMEDIATE transaction, as before.
- **Durable Object limits hold on files too.** A native connection allows 100 bound parameters, 5 compound SELECT terms and 50-byte LIKE patterns. Any statement that would fail online therefore fails in the native suite. The suite caught every site that Step 0 predicted:
  - Tag hydration, subtask counts, Also In and export now chunk at 100;
  - the Note snippet query chunks at 99, because its MATCH term takes one parameter;
  - Removed matches names with `instr(lower(name), lower(?))`.
- **The version lives in `schema_meta`** (schema v29). Files also keep `PRAGMA user_version` in step, so an older Tasknotes still refuses a newer file. The shipped v1–v28 migration SQL is unchanged: on a Durable Object its `PRAGMA user_version = N` is taken out and recorded in `schema_meta`, and a new database migrates in one transaction.
- **The five Step 0 rules:**
  1. A transaction that deferred keys runs `foreign_key_check` before it commits, and is refused if a key is broken.
  2. `IN` lists are chunked at 100 parameters.
  3. Removed name search uses `instr`, not LIKE.
  4. Integers are bound as decimal text and written `CAST(?N AS INTEGER)`, so every i64 is exact.
  5. The storage layer neither unwraps nor panics. The domain code has one `expect`: it reads the Style allow-list that is compiled into the binary, and a test checks that list. Slice indexing is not audited. A panic that still happens is caught by the Worker (see "The Worker", panic guard).
- **Native only.** These stay native: file Backups and restore, exports written to files, the AI access file and the upgrade lock. Online, Snapshots in R2 do the work of the first two (ADR 0020, built in Ticket 01).
- **Proof.** One scenario, `tasknotes_core::conformance`, runs on a file (`tests/conformance.rs`) and inside a Durable Object in Miniflare (`crates/tasknotes-do-harness`). Both runs must produce the same report, line for line.
- **The whole suite runs online too (2026-12-10).** The core's integration tests open their database through one seam, `tests/support` (`TestDb`). The harness's `build.rs` brings them into a Durable Object. Each test then runs in a fresh object, in Miniflare.
  - 310 run there, and 105 stay native-only. Each of those carries `#[cfg(not(target_arch = "wasm32"))]` and a reason: file Backups, upgrades of older files, exports to files, the AI access file, a clock that must move between two writes, and several writers at once.
  - A Durable Object's clock stands still while one request runs. Online, every write is its own request, so time still moves between writes.
  - `tests/storage_seam.rs` checks Step 0 rule 1 on both backends, through the same `write_transaction` call.

### The Worker (Ticket 01, 2026-12-10)

- **The crate.** `crates/tasknotes-worker` (workers-rs 0.9) has one Durable Object class, `Account`, named by the database id. Each request builds a `TaskStore` on `ctx.storage` for its interface and calls one core function:
  - `run_command` for `POST …/commands`;
  - `rows_page` for `GET …/rows`;
  - `feed_after` for the feed.

  The Worker holds no rule.
- **Feed sockets** use the hibernation API.
  - Each socket keeps its read position as an attachment, so the position survives hibernation.
  - The backlog is sent before the upgrade request ends, and a command cannot run in between. The first entry a socket gets is therefore exactly the one after its `after`.
  - After each command that changed something, every open socket is caught up from its own position.
- **Sign-in is a stub** until Ticket 02: a bearer token from the `TASKNOTES_DEV_TOKEN` secret, checked in constant time. A Worker without the secret, or with one shorter than 32 characters, refuses every request.
- **Panic guard.** A Rust panic in wasm is a trap, and a trap ends every request in flight on that instance; the caller then waits until the runtime's own timeout (30 s in `wrangler dev`). `src/entry.mjs` wraps the Rust entry points: it races each request against the instance's `error` event for a `WebAssembly.RuntimeError` and answers `500 {code: "internal"}` in about 0.1 s. The transaction the panic interrupted is not committed, and worker-build's shim gives the next request a fresh instance. A test builds the Worker with the `panic-probe` feature, whose `POST …/panic` writes and then panics inside a transaction. With the guard taken out, that test fails on its 10 s timeout.
- **Not deployed.** `wrangler.toml` has no route and `workers_dev = false`.
- **Tests.**
  - `npm test` runs 9 API tests against `wrangler dev`, and CI runs them in the `worker` job.
  - A mutation that stops the live sending makes 2 of them fail.

### Time zone (Ticket 01, 2026-12-10)

- **Stored.** Schema v31 adds `account_settings`, one row: `time_zone` (an IANA name), `revision` and `updated_at`. It is fed like any data row, so every Device Copy reads the same zone.
- **Read.** `calendar::TimeZone::named` reads a zone from a time-zone database bundled into the core (the `jiff` crate), so a Mac, Windows and a Durable Object give the same day for the same instant, daylight saving included. The `localtime_r` call and its UTC fallback on other systems are gone.
- **Used.** Daily Backups (Snapshots later, ADR 0020) and the Pomodoro history read their days from it. A Pomodoro session still keeps its own UTC offset from the device it ran on; only a session stored before schema v23, which has none, falls on the Account's zone. Overdue marks stay in the window.
- **Set.** `set_time_zone` (a command, desktop only, with a revision check) takes only a known IANA name. A file starts in the Mac's own zone and a Durable Object in UTC; the desktop app gives the Account its Mac's zone whenever the two differ (each backup check), so a file's days stay where they were. Ticket 02 sets it from the device that signs in.
- **Cost.** The bundled database adds about 300 KB to the Worker's wasm (1,745,746 bytes, 578,910 gzipped).

### Images, Snapshots and the website's interface (Ticket 01, 2026-12-10/11)

- **R2.** The Worker binds one bucket as `FILES`. Image bytes sit at `accounts/<account>/images/<id>`, and Snapshots at `accounts/<account>/snapshots/<id>.json`. In `wrangler dev` this is Miniflare's local bucket. ADR 0020's Implementation note has the details.
- **`web` (schema v33).** The website is an interface of its own, with the rights of the person's own window (`Interface::is_persons_own`): it sees private Notes, decides Bulk Changes and may restore. The CHECK constraints of `audit_entries` and `bulk_requests` accept it. SQLite cannot change a CHECK in place, so the migration rebuilds both tables from their own definitions. Rows, append numbers, indexes and triggers are kept, and a test upgrades a v32 file with data.
- **The acting Account.** Every Audit Entry gets `account_id`. A store acts for an Account through `TaskStore::acting_account`; on a file used without an Account the column stays NULL. Until Ticket 02 the Worker names the database's own Account. The Agent Key name comes with Agent Keys (Ticket 02, ADR 0018).
- **The 5,000-Task numbers (`npm run bench`, `wrangler dev`, loopback).**
  - A command: median 5 ms, p95 under 10 ms.
  - A page of 100 rows: median 3.9 ms.
  - Every Task row for a new copy: 71 ms.
  - A Manual Snapshot: 67 ms (3.9 MB).
  - A Restore: 279 ms.
  - The wasm: 663 KB gzipped (613 KB after `wasm-opt -Oz`), against 3 MB.
  - Ticket 01's Comments have the full table.

