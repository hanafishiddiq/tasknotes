# 03: The Mac app works in an Account

**What to build:** The Mac app signs in, keeps a Device Copy, shows every change at once as a Pending Change, follows the change feed, and goes Offline gracefully. On the owner's first sign-in, it moves the local data into the owner's Account once. This completes "Database Online" for the owner (spec: Architecture, Clients; ADR 0016).

**Blocked by:** 01, 02

**Status:** ready-for-agent. Moving the real data needs the owner's "ya" on the day.

**Implementation:** built on `feat/batch6-03-mac-app` (2026-12-11), Draft PR. Waiting on the owner: the dry run on a copy of the real data, the real move, the install build, and the in-window budget with a real wheel; see Comments.

## Acceptance criteria

- [x] **Transport seam.**
  - The React app reaches the core only through one transport interface, with the desktop implementation in this ticket.
  - Desktop-only features (Pomodoro, sound, tray, Quick Capture, window placement) sit behind a capability check that the website will answer "no".
  - Existing window tests pass unchanged.
- [x] **Desktop sign-in.**
  - Sign-in goes through the system browser with a loopback redirect (PKCE).
  - The device session is stored in macOS Keychain.
  - Sign-out removes this device's Device Copy and session after saying so, never the Account's data.
  - Settings gains the display name and Agent Keys (create, shown once, list with last use, revoke).
- [x] **Device Copy.**
  - A new SQLite file per Account in the app data folder. The pre-Account database is never opened for writing again, reused or erased.
  - Every list page, search and open Task reads from it, with no network on the path of a click (asserted by a test transport that fails on network use).
- [x] **Pending Changes.**
  - A change applies to the Device Copy within a frame and is sent as a command.
  - Confirmed, it stays. Refused, it is rolled back and the window shows the refusal as it shows a conflict today.
  - Feed rows apply as data, then pending commands replay on top. Tests cover interleavings: a remote edit arriving before the device's own confirmation, a refused change under another pending one, and a reconnect mid-sequence.
- [x] **Offline.**
  - Under about 30 seconds of lost connection nothing visible happens.
  - After that, a quiet "Offline, read only" banner appears and edits are disabled with a reason, except Quick Capture and finished Pomodoro Sessions, which wait as Pending Changes.
  - On reconnect, Pending Changes are sent and the feed resumes from the last sequence number.
- [x] **Live updates.** A change made through another client (a test client or the CLI) appears in the open window within 1 s (p95 of 50 trials, recorded), without disturbing a Task with unsaved text (current rule kept).
- [ ] **Budget**, measured on an awake screen with a synthetic 5,000-Task Account and recorded against the batch-2 baseline:
  - list page under 50 ms;
  - feedback under 100 ms;
  - scrolling near 60 FPS with a real wheel.
- [ ] **One-time move** (ADR 0020). "Move my data to my Account" takes a local Backup, upgrades a copy of the local database to the latest schema, turns it into a Snapshot with its images, uploads it, and restores it into the new, empty Account. Every table travels, Also In links, view sorts, Bulk Changes and settings included, with rows, timestamps, revisions and history unchanged (no command replay).
  - Row counts per table before and after are shown; they must match.
  - Proven first on synthetic data, then as a dry run on a copy of the owner's real database into a local `wrangler dev` Account (nothing uploaded, the owner's "ya" first), then for real after the owner's "ya".
  - Safe to retry: a second attempt into a non-empty Account is refused.
- [ ] **Pomodoro, sound, menu bar, Quick Capture** work as before, and finished Pomodoro Sessions are written to the Account.
- [x] **Local Backups** stop after sign-in. The last pre-move Backups stay on the Mac and are never pruned.
- [x] **The Directory learns each Account's time zone.** When the Mac app sends its time zone to the Account, the Directory's `accounts.time_zone` column is filled as well. Until now the column exists but stays empty; the Account's own store holds the zone that is used (found in Ticket 02's review, 2026-12-11).
- [x] **The local mode of the CLI and `tasknotes-mcp` ends** (moved here from Ticket 02 by the owner, 2026-12-11). After the move, both only reach the Account with an Agent Key. `--data-dir`, `TASKNOTES_DATA_DIR`, the `ai_access` file and `tasknotes access grant` are retired with a message pointing to Agent Keys. The local tests marked `local_only` are removed or moved to the core's own suites.

## Owner steps

- "Ya" for the dry run on a copy of the real data (local only), then "ya" for the real move once its counts match.
- Install the new Mac build: one install, after the agent's backup, as in earlier batches.

## Comments

### 2026-12-11 · implementation (agent)

Commits on `feat/batch6-03-mac-app`: `c7fd1f9` (core Device Copy), `206653b` (client sign-in, keychain, move), `f7dffff` (Directory time zone, the Mac suite against `wrangler dev`), `489025e` (the app), and the commit retiring the local mode. Synthetic data only; nothing deployed.

Evidence per criterion:
- **Transport seam.** `src/lib/transport.ts` is the only file that imports `@tauri-apps`. `src/capabilities.test.tsx` shows that a platform answering "no" shows no Pomodoro, sound, menu bar or Quick Capture, and asks the shell for none of them. All 57 existing window test files pass unchanged; there are 59 files and 1,718 tests in all.
- **Desktop sign-in.** `tasknotes_client::sign_in` (loopback on 127.0.0.1, SHA-256 challenge) and the Keychain (`keychain.rs`; its real-Keychain test uses the service `tasknotes-test` and was run by hand). `tests/online.rs` signs in through a fake browser against `wrangler dev`. `tests/signed.rs` shows that sign-out forgets the session and the copy but never the old data. Settings: `AccountSettings.tsx` holds the display name, Agent Keys (shown once, last use, revoke after asking), and sign-out naming the unsent changes (`src/account.test.tsx`).
- **Device Copy and Pending Changes.** `accounts/<id>/copy.db`. Core `tests/device_copy.rs` (12 tests) covers a remote edit before the device's confirmation, a refused change under another pending one, a reconnect mid-sequence, a resync, and a gap. Client `tests/session.rs::every_read_and_a_change_stay_off_the_network` uses a transport that panics on any network use.
- **Offline.** `session.rs::a_short_loss_shows_nothing_and_a_long_one_is_offline_read_only`: Quick Capture and a finished Pomodoro Session are taken while offline, and every other edit is refused with the reason. `AccountNotices` shows the "Offline, read only" banner.
- **Live updates.** Against local `wrangler dev`, 50 trials: **p50 44 ms, p95 57 ms, max 83 ms** (`desktop.test.mjs` reports the `LIVE-UPDATE` line). The window checks at once on the `applied` event, and its rule for unsaved text is unchanged.
- **Budget at the Device Copy seam** (release build, synthetic 5,000-Task Account, `cargo test --release --test session budget -- --ignored --nocapture`):
  - copy built in 0.74 s;
  - list page p95 4.9 ms and search page p95 6.9 ms (target 50 ms);
  - change feedback: p95 50 ms for a burst of 100 changes, p95 22 ms one at a time (target 100 ms).

  The first run showed a p95 of 86 ms for the burst: the window's write and the sender's met in SQLite's busy handler. Writes to the copy now take turns inside the process (`DeviceCopy::writing`).
  - Against the earlier record: there is no file named the batch-2 baseline. The closest is Ticket 17's (`docs/qa/ticket-17-performance-2026-10-30.md`), 50,000 Tasks at the core seam: first page p95 0.57–0.97 ms, one List 1.37 ms. In the window it was: open a row 21 ms, next page 33 ms.
  - The copy's 4.9 ms is measured while the session's sender and follower run on the same file, so the two are not the same measure.
  - The window's own timings and scrolling are measured again on the installed build.
- **One-time move.** `tests/moving.rs` builds a synthetic v28 database. It shows that every table and image arrives unchanged, the original file's digest and version are untouched, `before-account/` keeps 3 files, and a second move is refused. `online.rs` makes the move over HTTP into `wrangler dev` (`MOVE-COUNTS`, before equals after), and the second attempt answers `account_not_empty`. Mutation checks: opening the old file through `TaskStore::open`, or skipping the images, each fail the test.
- **Local Backups** stop after sign-in: the app's daily Backup is gone, and Backups in Settings are the Account's Snapshots. The JSON export comes from the Account.
- **Directory time zone.** `set_time_zone` through the Mac fills `accounts.time_zone` (`signin.test.mjs`, core `directory.rs`).
- **Local mode retired.**
  - `--data-dir`, `TASKNOTES_DATA_DIR`, `access grant` and a missing key each answer with a message pointing to Agent Keys (`crates/tasknotes-cli/tests/agent_key.rs`, `crates/tasknotes-mcp/tests/agent_key.rs`).
  - `ai_access` is deleted from the core.
  - The CLI and MCP suites now run in-process on `run_in_account` and the stdio bridge plus `remote::answer`, the same code the Account runs. They still run against `wrangler dev` in `thin.test.mjs`.
  - The guard once called `local_only()` is now `remote_run()`: it marks tests that also seed the Account's store directly, which run in-process only. None of them tests the local mode.
  - Tests of the local file itself are gone: access file, local Backups and restores, lock waits, newer schema, the network-port check, and rmcp's skipping of unparsable lines. The lock-wait test moved to core `task_store.rs`; the newer-schema check was already in the core.
  - `crates/tasknotes-e2e` is removed. It drove three processes on one local file, which no longer exists. Its guarantees now live in core transactions, the Worker's suites and `thin.test.mjs`.

Fixed after `/code-review` (2026-12-11):
- A refused change now makes the window read again, so it stops showing it (`outside-changes.test.tsx`).
- The dropped changes' notice names each change and survives the reload a rebuilt copy brings (`account.test.tsx`).
- A move cut off after its rows arrived is finished by trying again, and a finished move is still refused (`moving.rs::a_move_cut_off_after_its_rows_is_finished_by_trying_again`).
- Signing in to another Account no longer deletes the earlier copy silently.
- The new Task's image check is one core function, `DraftImage::shown_in`, shared by the shell and the core.

Decisions taken (each can be changed):
- Adding a Task works offline: Quick Capture's shortcut lands in the Task view's New task field, so the two cannot be told apart.
- Offline edits are refused when tried, with the reason, under the banner. They are not greyed out beforehand: the owner's choice.
- The Mac app's Backups list, create and restore the Account's Snapshots.

### 2026-12-11 · the dry run on a copy of the owner's database (agent, with the owner's "ya")

- **The copy.** The installed app was open, and there was no `-wal` file. The copy's SHA-256 matched the original before and after copying, and `integrity_check` was ok (schema 28).
- **The run.** The copy went into a fresh synthetic Account in local `wrangler dev`, with the fake Google: `TASKNOTES_DRY_RUN_DB=… node --test --test-name-pattern "dry run" test/desktop.test.mjs`, which runs `online.rs::a_dry_run_of_the_move`.
- **Result: passed.**
  - Every one of the 17 tables arrived row for row as read, after the upgrade to the latest schema, and counts before equalled after.
  - The image's bytes read back from the Account with the same SHA-256.
  - A Mac signed in to the Account built a copy with the same rows.
  - A second move was refused with `account_not_empty`.
  - The file named was never written: same SHA-256. Reading it through SQLite left an empty `-wal` and the `-shm` index beside it, which is how a read that sees an unflushed WAL works.
  - The move took 0.2 s.
  - The counts went to the owner in the session, not into this public repository.
- **Clean-up.** Nothing left this Mac. wrangler dev's state and `.dev.vars` were removed by the run, the copy and its Backups were deleted, and the original's SHA-256 is unchanged.

Still open:
- 🔒 the real move;
- 🔒 one install build;
- the in-window budget on an awake screen with a real wheel (scrolling FPS, feedback through the window), measured on the installed build;
- a native check that Pomodoro, sound, menu bar and Quick Capture work and that a finished session reaches the Account.

After the install, Claude's local `tasknotes` MCP needs an Agent Key (`TASKNOTES_AGENT_KEY` or the keychain) and `TASKNOTES_URL`: the old data-directory mode is refused.

