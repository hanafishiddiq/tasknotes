# Images move to R2; Backups become Snapshots

Status: accepted (2026-12-09, batch 6 design); amends ADR 0012 and the Backup and Restore entries of the glossary; not built yet.

ADR 0012 kept image bytes in SQLite so that one database file carried everything into Backups. A Durable Object row holds at most 8 MB, while a Task image may be 10 MB. The Durable Object also refuses the statements `backup.rs` is built on (`VACUUM INTO`, `ATTACH`, the backup API, file locks).

## Decision

- **Images.** Image bytes live in R2 under the Account and image id. The Account's database keeps one row per image (id, type, size, SHA-256, created time). The rules of ADR 0012 stay as they are:
  - PNG, JPEG, GIF and WebP only, checked by their first bytes;
  - 10 MB at most;
  - never deleted, and audited when added.

  Clients upload through the Worker, which checks type, size and quota before storing. Device Copies keep the bytes of images they have shown, so a Task's notes open without waiting.
- **Snapshots.**
  - Every Account gets a Daily Snapshot: a consistent dump of its database plus the list of images it refers to, written to R2 and kept under the existing 7 daily, 4 weekly and 3 monthly retention.
  - A Manual Snapshot is taken on request, with the 10 newest kept.
  - A Pre-restore Snapshot is taken before every Restore and never pruned automatically.
  - Cloudflare's 30-day point-in-time recovery of Durable Objects stays the Operator's tool for disasters. It is not a person's Restore.
- **Restore.** A person restores their own Account from Settings, choosing a Snapshot. The ADR 0005 and glossary rules still hold:
  - Audit Entries since the Snapshot are kept;
  - Exclude from AI stays as it is now;
  - decided Bulk Changes stay decided;
  - everything gets new revisions.

  A Restore never touches another Account's database. Every Device Copy of the restored database, the Members' copies of its Shared Lists included, receives a `resync` and rebuilds (ADR 0016).
- **Moving the pre-Account data.** The owner's local database is upgraded to the latest schema on a copy, dumped exactly like a Snapshot, uploaded with its images, and restored into the new Account. Rows, timestamps, revisions, Progress Entries and Audit Entries arrive byte for byte, with no command replayed (ADR 0005); the Account is new and empty, so nothing has changed since and revisions stay as they were. Counts per table are compared before and after.
- **Export.** It does not change. JSON still carries images in Base64 and Markdown still writes them to `Tasks/images/`, with the bytes now read from R2.
- **The Mac's local Backups** stop once it signs in. The last local Backups taken before the move into the Account are kept on the Mac and never pruned.

## Consequences

- An image in R2 is shared by the live data and every Snapshot. Since nothing deletes images (ADR 0002), a Snapshot can always be restored with its images. The one exception is Account Deletion, which erases the Account's R2 prefix together with its Snapshots (ADR 0017).
- Storage counts against the Account's quota for the live database and images, not for Snapshots.
