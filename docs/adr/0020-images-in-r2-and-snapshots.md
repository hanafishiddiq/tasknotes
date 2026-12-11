# Images move to R2; Backups become Snapshots

Status: accepted (2026-12-09, batch 6 design); amends ADR 0012 and the Backup and Restore entries of the glossary; built in batch 6 Ticket 01 (2026-12-10), local only.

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

## Implementation (batch 6, Ticket 01, 2026-12-10)

- **Images.**
  - Schema v32 gives every image row its `size` and `sha256`. `bytes` stays for files and is NULL on a Durable Object.
  - The Worker checks the bytes with ADR 0012's rules, stores them at `accounts/<account>/images/<id>`, then records the image as the command `add_stored_task_image`.
  - Bytes no row names after that command are removed from R2; images themselves are never deleted.
- **Snapshot format.** A Snapshot is JSON, not a SQLite file:
  - every fed table but `account_settings`, each row as the feed writes it, in key order;
  - the list of images.

  The same format comes from a file and from a Durable Object, so the pre-Account move (Ticket 03) uses it unchanged. A test loads a file's Snapshot into an empty Durable Object, and the Snapshot taken there has the same tables, character for character.
- **Daily Snapshots.** One is taken before an Account's first change of each day on its calendar, not on a timer. A day without changes has nothing new to keep.
- **Restore.** It shares its rules with file restores (`restore_rules.rs`). The live rows are set aside in staging tables inside the restoring transaction, since a Durable Object cannot attach a second database.
- **Not yet.**
  - Quota checks on upload: Ticket 02, with Accounts.
  - Erasing the R2 prefix on Account Deletion: ADR 0017's ticket.
  - The window's Settings for Snapshots.
  - Restoring a Snapshot taken under an older schema. Today only the current schema is accepted, which holds while the schema stays at v33. The next schema change must bring Snapshots forward too, by loading an older one through the same migrations a file Backup gets. Otherwise every kept Snapshot stops being restorable (review, 2026-12-11).
- **The one-time move (Ticket 03, 2026-12-11).** `tasknotes_client::moving` opens the pre-Account database read-only and copies it, with SQLite's backup API, into `before-account/` beside it. That folder is never pruned. It upgrades a second copy to the current schema, takes its Snapshot and counts its rows per table. It then sends the Snapshot to `POST /v1/db/<id>/import` and the images to `PUT …/images/<id>`, takes a Manual Snapshot of the Account and counts its rows. The move counts as done only when every table matches; `moved.json` records it. An Account that holds anything refuses (`account_not_empty`), so a second attempt changes nothing. The Mac app's Backups are now the Account's Snapshots, and its JSON export comes from the Account.
- **The owner's choice for Settings (2026-12-11).** Backups in Settings become the Account's Snapshots, with restore, rather than staying hidden. Built in batch 6 Ticket 08, which also carries the older-schema restore above.

