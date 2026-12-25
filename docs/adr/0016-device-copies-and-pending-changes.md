# Screens answer from a Device Copy; the Account online confirms

Status: accepted (2026-12-09, batch 6 design, owner decision Q2). The server half, commands and the change feed, is built in Ticket 01 (see Implementation); Device Copies come with Tickets 03 and 04.

The owner chose online-first (ADR 0015) on one condition: Tasknotes must stay responsive and never look laggy. A round trip to the server on every click or list page cannot meet that. From Indonesia to the nearest Cloudflare location is tens of milliseconds at best, and worse on a phone.

## Decision

Tasknotes uses a server-authoritative design with client prediction, the model Replicache made familiar, with the core as the mutator on both sides.

- **Device Copy.** Every signed-in client keeps one. On the Mac and on Windows it is a new SQLite file per Account, read and written by the native core (rusqlite); the pre-Account local database is never reused as one (ADR 0015). On the website it is the same core compiled to wasm with SQLite in the browser's Origin Private File System (rusqlite 0.38 or later with `sqlite-wasm-rs`). Should that prove unworkable in a browser, the fallback is an in-memory copy loaded from the Account, which is still served from memory. Every click and every list page reads only the Device Copy, never the network.
- **A change.** A person's change runs at once through the same core command on the Device Copy, so the screen changes within a frame, and becomes a Pending Change. The client sends the command, with the revision it read, to the Account's Durable Object. There the same command runs again, as the authority.
- **The change feed.** The Durable Object appends every applied change to a change feed with a sequence number, holding the rows it changed. Clients receive the feed over a hibernating WebSocket, apply it to their Device Copy, then replay their still-pending changes on top. When a client reconnects, it asks for everything after the last sequence number it has.
- **Resync.** The feed is kept for 30 days. A client whose last sequence number is older than that, and every client of a database that was just restored (ADR 0020), receives a `resync` event instead. It rebuilds the Device Copy from the Account in pages and keeps its Pending Changes: after the feed's 30 days it sends them as usual, and after a Restore it sends each to be kept as an Overwritten Version instead (ADR 0021, Ticket 07; until then they were dropped with a notice). CLI and MCP keep answering `database_restored` after a Restore, as they do today.
- **A refusal.** A refused change (`revision_conflict`, a permission, a limit) is taken out of the Device Copy and the person is told plainly, as the window does with a conflict today (PRODUCT principle "State is truthful").
- **Offline.** A connection lost for under about 30 seconds is invisible: changes wait as Pending Changes. Past that the device is Offline. It shows a quiet "Offline — your changes are sent when you're back" banner with how many wait, takes every edit as a Pending Change, and sends them once it is back; where they meet edits made elsewhere, ADR 0021 decides. Only approving or declining a Bulk Change waits to be online. (Until Ticket 07 the device was read only past the grace, but for Quick Capture and a finished Pomodoro Session.)
- **CLI and MCP keep no Device Copy.** They ask the Account online directly (ADR 0018). Their results are seconds-scale anyway, and a copy would only widen what could leak.

## Budget

- A list page drawn from the Device Copy in under 50 ms, and visible feedback to an interaction in under 100 ms.
- Scrolling near 60 FPS, as today.
- A change made on another device, or by a Member, visible within one second (p95) on a normal connection.
- A cold sign-in on a new device downloads the Account in pages. The first screen appears before the whole Account has arrived.

## Consequences

- **What goes over the wire.** Commands are sent instead of rows, so the server re-checks every rule, and a client cannot write a row the core would refuse.
- **The core needs three things it lacks today:**
  - a command envelope, so the same request can run on two hosts;
  - a change feed (sequence number and changed rows);
  - a way to apply feed rows to a Device Copy without re-running the rules.
- **Offline writes later.** Full offline editing becomes a matter of extending the Offline window, since Pending Changes already rebase. It needs its own decision on conflicts before it is enabled.
- **Two documents change.** The desktop's in-process data path (ADR 0001) remains for the Device Copy, and "Restore … windows must reload" becomes "every Device Copy of the restored database resyncs".

## Implementation

Ticket 01, 2026-12-10: the server half, in `tasknotes-core` (`src/commands.rs`, schema v30). It runs the same on a file and inside a Durable Object; the Miniflare conformance scenario proves it.

- **The envelope.** `{command, args, read_revision, client_change_id}`.
  - `command` names one of the core's writes as the window names them (`create_task`, `change_task`, …; 46 in `COMMANDS`). File Backups, restore and export are not commands; Snapshots replace them (ADR 0020).
  - `args` is the JSON the window sends today (camelCase).
  - `read_revision` is the last **feed sequence** the client's data includes. Item revisions stay in `args` (`expectedRevision`), as now. A command read before a Restore is refused with `database_restored` and changes nothing.
  - `client_change_id` is 1–100 characters.
- **One transaction.** `TaskStore::run_command` runs the command inside one write transaction, and the core's own writes nest in it as savepoints. On a file the command pins one connection for its length. On a Durable Object, nested `transactionSync` calls are savepoints already. A Bulk Change's rehearsal is rolled back inside it as before.
- **Refusals are answers.** A refusal by the core (`revision_conflict`, `removed`, …) is an outcome that is not `ok`. Like an applied change, it is kept and fed, with the rejected Audit Entry the core writes today. Storage failures and `database_restored` are not kept, so the same change can run later.
- **The feed.**
  - **Capture.** Triggers on the 16 data tables note each changed key while a command runs (`feed_state.capturing`). Writes outside a command note nothing, so the desktop pays one lookup per row.
  - **The entry.** The command reads the noted rows as they are now and appends them as one entry with the next sequence number. `last_seq` is kept in `feed_state`, so numbers never repeat, even after pruning.
  - **Rows.** Each row is `{table, key, row}`; `row` is `null` when the row is gone. Rows are listed parents first.
  - **Left out:** search tables (each copy's triggers rebuild them), the feed's own tables, the Restore Epoch, and blob columns (an image's bytes; ADR 0020).
  - **No change, no entry.** A command that changed nothing gets none.
- **Repeats.** The outcome is kept under `client_change_id` for 30 days. The same id again returns it with `replayed: true`, and nothing runs.
- **Retention and Restore.**
  - Each command forgets feed entries and kept outcomes older than 30 days.
  - `feed_after(after, limit)` answers `resync` to a reader whose next entry is gone, or who read before the last Restore.
  - `mark_feed_restored` marks a Restore. The Snapshot restore (ADR 0020) must call it, and must keep `last_seq` from before the restore.
- **Checked.**
  - The native suite has 14 tests for commands and the feed, among them a test that every table is fed or named as kept apart, with all its triggers.
  - The conformance scenario sends commands on both backends and compares the feed entry by entry.
  - A mutation that stops a Durable Object rehearsal from rolling back makes the harness fail.
- **Later in Ticket 01 (2026-12-10).**
  - The Account's settings (`account_settings`, schema v31) are fed too, as the first table, which makes 17.
  - An image added online is the command `add_stored_task_image`, sent by the Worker once the bytes are in R2. Its feed row carries the size and SHA-256, never the bytes.
  - A Snapshot restore and a load into an empty Account call `mark_feed_restored` inside their own transaction, and keep `last_seq`. Every copy then gets `resync`, as the Worker test of a restore shows.

- **The Mac app (Ticket 03, 2026-12-11).**
  - The copy is `accounts/<id>/copy.db` in the app data folder (`tasknotes_core::device_copy`). A Pending Change has deterministic ids (UUID v5 of its `client_change_id`), so the Account makes the same rows the copy predicted.
  - `tasknotes_client::session::Session` sends Pending Changes in order and follows the feed socket. After 30 s without the Account it reports Offline; after a refusal it rolls the change back and tells the window, which shows it as a conflict. Resync and Restore rebuild the copy from `rows` and report the changes that were dropped.
  - While Offline, only adding a Task and recording a finished Pomodoro Session are taken; every other edit is refused with the reason, under an "Offline, read only" banner. Quick Capture's shortcut lands in the Task view's New task field (batch 2), so the copy cannot tell the two adds apart and takes both.
  - A refused change makes the window read again, so it stops showing it. A rebuild's dropped changes are named in a notice that survives the window's reload.
  - The window reaches the shell through one transport (`src/lib/transport.ts`). Its capabilities (Pomodoro, sound, menu bar, Quick Capture, window placement) are all yes on the desktop.
  - The CLI and `tasknotes-mcp` reach only the Account. The local data directory, `ai_access` and `access grant` are retired (ADR 0018).
  - **Opening (2026-12-12).** The Account opens on a thread of its own, never the main one: macOS may ask the person before it hands over the device session, and WebKit cannot start the page while the main thread waits. Until the shell sends `opened`, `account_state` answers `opening` and the window says what it waits for.

- **The owner's decision on editing while Offline (2026-12-11).** Editing will be taken while Offline too. When the same item changed elsewhere, the version edited last by the clock wins, and the other is kept in a section of its own (likely in Settings). This answers "Offline writes later" above; it is built in batch 6 Ticket 07 (ADR 0021).

- **Editing while Offline (Ticket 07, 2026-12-12).** The Offline rule above now reads as ADR 0021 says; how it is built is in ADR 0021's implementation notes. The session admits every change Offline except a Bulk Change's decision; a resync keeps Pending Changes (after a Restore, as "keep as Overwritten"); a sign-out keeps a copy that still holds Pending Changes, and they are sent once this Mac signs in to the same Account again.

- **The website (Ticket 04, 2026-12-25).**
  - **One engine, one list of commands.** What the Mac's session decided (what to send next, what an answer means, Offline, the grace, resync) moved into `tasknotes_client::engine`, which does no I/O. The Mac's threads and the website's Web Worker (`crates/tasknotes-web`, `src/web/keeper.ts`) both ask it. `tasknotes_client::window` answers the window's commands for both.
  - **Where the copy is.** SQLite in wasm (`sqlite-wasm-rs`) over synchronous access handles in the Origin Private File System. Only one tab can hold those, so a Web Lock guards them. The tab in sight has the file. A tab that goes out of sight sends what waits, closes the file and lets go of it; a tab that cannot have it within 1.5 seconds works from a copy in memory.
  - **The copy in memory** is also what a private window gets. Such a copy goes with its tab, so past the grace the tab is read only, and the browser asks before closing it while a change waits. Where the copy is kept, editing Offline works as ADR 0021 says.
  - **Before the whole Account is here** the window shows the first Tasks. The engine takes no change until the copy is whole, so a change made meanwhile waits for that moment.
  - **A dead line.** A browser does not always notice that its network went away: the feed is asked for a sign of life every 20 seconds and given up after 8 without an answer. The Durable Object answers without waking.
  - **Not there:** opening the website with no network at all (no service worker), the Pomodoro timer, sound, the menu bar and Quick Capture. The focus record is shown to read.
