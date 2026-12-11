# 08: Snapshots in Settings

**What to build:** Settings' Backups section shows the Account's Snapshots (Daily, Manual and Pre-restore), takes a Manual Snapshot on request, and restores the Account from a chosen Snapshot. This replaces the local Backups list, which stopped at sign-in (ADR 0020).

**Blocked by:** 03 (merged).

**Status:** ready-for-agent. The owner chose it on 2026-12-11. Each production deploy needs the owner's "ya"; a restore of the owner's real Account needs the owner's own "ya" on the day.

**Implementation:** built on `feat/batch6-08-snapshots-in-settings` (2026-12-11); see ADR 0020, "Implementation (batch 6, Ticket 08)". Merged as PR #74 (`57d12d9`) and deployed (Worker version `526ffe03`) on 2026-12-11 with the owner's "ya". The Mac app shows the new section after its next install build.

## The owner's decision (2026-12-11)

Backups in Settings become the Account's Snapshots, including restore. Hiding Backups until later was the other choice; the owner did not take it, because the data now lives online.

## Acceptance criteria

- Settings lists the Account's Snapshots, newest first, with their kind (Daily, Manual, Pre-restore), time and size. Pre-restore Snapshots are marked as never pruned.
- "Take a Snapshot now" makes a Manual Snapshot; the 10 newest Manual Snapshots are kept.
- Restore asks first, names what it keeps (Audit Entries since the Snapshot, per ADR 0005 and the glossary), takes a Pre-restore Snapshot, restores, and every Device Copy rebuilds through `resync`, this Mac's included, without losing the window.
- The same rules and wording on the website later (Ticket 04): the section sits behind the transport seam, not the desktop shell.
- **Older schemas.** A Snapshot taken under an older schema loads through the same migrations a file Backup gets, so kept Snapshots stay restorable after the next schema change (ADR 0020, review 2026-12-11). Proven with a Snapshot fixture from the previous schema.
- The JSON export in Settings comes from the Account (ADR 0020), unchanged in shape.
- Tested at the highest seam: window tests with the test transport, core tests for restore rules, and the Worker suite in `wrangler dev` with the fake Google. Synthetic data only.

## Owner steps

- "Ya" for the production deploy.
- Optional: one restore of a test Account on production before trusting it with the real one.
