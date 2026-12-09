# 01: Core on Cloudflare

**What to build:** Make `tasknotes-core` run as each Account's database inside a Cloudflare Durable Object with SQLite storage, with the rusqlite backend kept, and expose it through a Worker. The Worker takes command envelopes and streams a change feed over WebSocket. Images move to R2, and Backups become Snapshots. This is the online half of "Database Online" (spec: Architecture, Images and Snapshots; ADR 0015, 0016, 0020). Nothing is deployed to `tasknotes.adamaja.store` in this ticket; everything runs in `wrangler dev` / Miniflare and, for the go/no-go step, in a throwaway Durable Object on the owner's Cloudflare account with synthetic data only.

**Blocked by:** None

**Status:** ready-for-agent. Step 0 needs the owner to sign Wrangler in to their Cloudflare account.

**Implementation:** not started

## Step 0: go/no-go (stop and report before step 1)

Build the smallest Worker in Rust (workers-rs) that opens a SQLite-backed Durable Object and proves three things:
- [ ] `transactionSync` called from Rust (hand-written wasm-bindgen extern over `Storage::as_raw()`) commits on success and rolls back on error, including after a failed statement in the middle.
- [ ] FTS5 with `tokenize='unicode61 remove_diacritics 2'` creates, indexes and matches a prefix query with an accent ("cafe" finds "café"), and `snippet()` works.
- [ ] A schema copied from the core's v28 migrations is accepted statement by statement, with every refused statement listed. Also checked against 100 parameters, 5 compound SELECTs and 50-byte LIKE patterns: the heaviest list query (custom order with Also In), every `IN (…)` list (`notes.rs`, `also_in.rs` and `subtasks.rs`, which chunk by 500 today, and the unchunked tag list in `organization.rs`), the `LIKE '%' || ? || '%'` search in `removed.rs`, and a `WITH RECURSIVE` tree walk. Each that does not fit is listed with its fix (smaller chunks, a different match).

Write the results to the ticket's Comments with the evidence (commands, output). **Any failure: stop, report to the owner with the VPS fallback (ADR 0015), and wait.**

## Acceptance criteria

- [ ] **Storage seam.** A `Db` seam in the core with two backends: rusqlite (native, unchanged behaviour) and Durable Object `SqlStorage` (wasm32). No module outside the backends names rusqlite or `SqlStorage`. The full existing core suite passes on rusqlite, and runs green against the Durable Object backend through a Miniflare harness. Tests that only exist for file backups are marked native-only, with a reason.
- [ ] **Migrations.** The version lives in a `schema_meta` table on both backends. A v28 database opened by the new core upgrades without changing any row, as with every earlier migration.
- [ ] **Commands and feed.**
  - A command envelope `{command, args, read_revision, client_change_id}` runs one core write in one transaction.
  - The applied change appends its changed rows to a change feed with a gap-free sequence number.
  - A repeated `client_change_id` is answered from the first result, never applied twice.
  - The feed is kept 30 days. A reader further behind, and every reader after a Restore, gets a `resync` event; CLI and MCP keep answering `database_restored`.
- [ ] **Worker API.**
  - `POST /v1/db/<id>/commands` and paged reads.
  - A hibernating WebSocket at `/v1/db/<id>/feed?after=<seq>` that resumes exactly after the given sequence.
  - Auth is a stub here; Ticket 02 replaces it.
- [ ] **Time zone.** Each database stores an IANA time zone. Calendar-day logic in the core (daily Snapshot, Pomodoro today) uses it on both backends. The non-Unix UTC fallback in `calendar.rs` is gone. Overdue marks stay in the window (`src/lib/deadlines.ts`).
- [ ] **Images.**
  - Bytes go to R2 at `accounts/<account>/images/<id>`, and metadata rows stay in the database.
  - The ADR 0012 checks hold: first bytes, 10 MB, no SVG, audited, never deleted.
  - Export still embeds or writes the bytes.
- [ ] **Snapshots.**
  - Daily (7/4/3), Manual (10 newest) and Pre-restore (never pruned) Snapshots go to R2.
  - A Snapshot can also be made from a rusqlite database (the pre-Account move in Ticket 03 uses it) and restored into an empty Account byte for byte, revisions kept.
  - Restore keeps the glossary's Restore rules: Audit Entries since the Snapshot kept, Exclude from AI as now, decided Bulk Changes decided, new revisions.
  - A test restores a synthetic Account and compares it with the original.
- [ ] **Audit.** Audit Entries carry the Account id, and Audit Entries and Bulk Changes accept the `web` interface: a migration rebuilds the CHECK constraints in `audit.rs` (`interface`) and `bulk.rs` (`requested_by`, both constraints).
- [ ] **Evidence.**
  - Measured on a synthetic 5,000-Task Account in `wrangler dev`: a command round trip and a page read, with the numbers recorded.
  - `wasm-opt` size of the Worker recorded against the Workers size limit.
- [ ] **Documentation.** ADR 0015/0016/0020 get an "Implementation" note, and README gets a section on the Worker.

## Comments
