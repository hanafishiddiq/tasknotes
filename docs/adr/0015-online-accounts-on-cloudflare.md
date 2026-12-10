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
  5. The storage layer neither unwraps nor panics. The domain code has one `expect`: it reads the Style allow-list that is compiled into the binary, and a test checks that list. Slice indexing is not audited. The Worker step still needs a guard that answers a request even after a panic.
- **Native only.** These stay native, until Snapshots on R2 replace them (ADR 0020): file Backups and restore, exports written to files, the AI access file and the upgrade lock.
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
- **Not deployed.** `wrangler.toml` has no route and `workers_dev = false`.
- **Tests.**
  - `npm test` runs 8 API tests against `wrangler dev`, and CI runs them in the `worker` job.
  - A mutation that stops the live sending makes 2 of them fail.

