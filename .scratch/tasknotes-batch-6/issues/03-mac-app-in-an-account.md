# 03: The Mac app works in an Account

**What to build:** The Mac app signs in, keeps a Device Copy, shows every change at once as a Pending Change, follows the change feed, and goes Offline gracefully. On the owner's first sign-in, it moves the local data into the owner's Account once. This completes "Database Online" for the owner (spec: Architecture, Clients; ADR 0016).

**Blocked by:** 01, 02

**Status:** ready-for-agent. Moving the real data needs the owner's "ya" on the day.

**Implementation:** not started

## Acceptance criteria

- [ ] **Transport seam.**
  - The React app reaches the core only through one transport interface, with the desktop implementation in this ticket.
  - Desktop-only features (Pomodoro, sound, tray, Quick Capture, window placement) sit behind a capability check that the website will answer "no".
  - Existing window tests pass unchanged.
- [ ] **Desktop sign-in.**
  - Sign-in goes through the system browser with a loopback redirect (PKCE).
  - The device session is stored in macOS Keychain.
  - Sign-out removes this device's Device Copy and session after saying so, never the Account's data.
  - Settings gains the display name and Agent Keys (create, shown once, list with last use, revoke).
- [ ] **Device Copy.**
  - A new SQLite file per Account in the app data folder. The pre-Account database is never opened for writing again, reused or erased.
  - Every list page, search and open Task reads from it, with no network on the path of a click (asserted by a test transport that fails on network use).
- [ ] **Pending Changes.**
  - A change applies to the Device Copy within a frame and is sent as a command.
  - Confirmed, it stays. Refused, it is rolled back and the window shows the refusal as it shows a conflict today.
  - Feed rows apply as data, then pending commands replay on top. Tests cover interleavings: a remote edit arriving before the device's own confirmation, a refused change under another pending one, and a reconnect mid-sequence.
- [ ] **Offline.**
  - Under about 30 seconds of lost connection nothing visible happens.
  - After that, a quiet "Offline, read only" banner appears and edits are disabled with a reason, except Quick Capture and finished Pomodoro Sessions, which wait as Pending Changes.
  - On reconnect, Pending Changes are sent and the feed resumes from the last sequence number.
- [ ] **Live updates.** A change made through another client (a test client or the CLI) appears in the open window within 1 s (p95 of 50 trials, recorded), without disturbing a Task with unsaved text (current rule kept).
- [ ] **Budget**, measured on an awake screen with a synthetic 5,000-Task Account and recorded against the batch-2 baseline:
  - list page under 50 ms;
  - feedback under 100 ms;
  - scrolling near 60 FPS with a real wheel.
- [ ] **One-time move** (ADR 0020). "Move my data to my Account" takes a local Backup, upgrades a copy of the local database to the latest schema, turns it into a Snapshot with its images, uploads it, and restores it into the new, empty Account. Every table travels, Also In links, view sorts, Bulk Changes and settings included, with rows, timestamps, revisions and history unchanged (no command replay).
  - Row counts per table before and after are shown; they must match.
  - Proven first on synthetic data, then as a dry run on a copy of the owner's real database into a local `wrangler dev` Account (nothing uploaded, the owner's "ya" first), then for real after the owner's "ya".
  - Safe to retry: a second attempt into a non-empty Account is refused.
- [ ] **Pomodoro, sound, menu bar, Quick Capture** work as before, and finished Pomodoro Sessions are written to the Account.
- [ ] **Local Backups** stop after sign-in. The last pre-move Backups stay on the Mac and are never pruned.
- [ ] **The Directory learns each Account's time zone.** When the Mac app sends its time zone to the Account, the Directory's `accounts.time_zone` column is filled as well. Until now the column exists but stays empty; the Account's own store holds the zone that is used (found in Ticket 02's review, 2026-12-11).
- [ ] **The local mode of the CLI and `tasknotes-mcp` ends** (moved here from Ticket 02 by the owner, 2026-12-11). After the move, both only reach the Account with an Agent Key. `--data-dir`, `TASKNOTES_DATA_DIR`, the `ai_access` file and `tasknotes access grant` are retired with a message pointing to Agent Keys. The local tests marked `local_only` are removed or moved to the core's own suites.

## Owner steps

- "Ya" for the dry run on a copy of the real data (local only), then "ya" for the real move once its counts match.
- Install the new Mac build: one install, after the agent's backup, as in earlier batches.

## Comments
