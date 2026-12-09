# Screens answer from a Device Copy; the Account online confirms

Status: accepted (2026-12-09, batch 6 design, owner decision Q2); not built yet.

The owner chose online-first (ADR 0015) on one condition: Tasknotes must stay responsive and never look laggy. A round trip to the server on every click or list page cannot meet that. From Indonesia to the nearest Cloudflare location is tens of milliseconds at best, and worse on a phone.

## Decision

Tasknotes uses a server-authoritative design with client prediction, the model Replicache made familiar, with the core as the mutator on both sides.

- **Device Copy.** Every signed-in client keeps one. On the Mac and on Windows it is a new SQLite file per Account, read and written by the native core (rusqlite); the pre-Account local database is never reused as one (ADR 0015). On the website it is the same core compiled to wasm with SQLite in the browser's Origin Private File System (rusqlite 0.38 or later with `sqlite-wasm-rs`). Should that prove unworkable in a browser, the fallback is an in-memory copy loaded from the Account, which is still served from memory. Every click and every list page reads only the Device Copy, never the network.
- **A change.** A person's change runs at once through the same core command on the Device Copy, so the screen changes within a frame, and becomes a Pending Change. The client sends the command, with the revision it read, to the Account's Durable Object. There the same command runs again, as the authority.
- **The change feed.** The Durable Object appends every applied change to a change feed with a sequence number, holding the rows it changed. Clients receive the feed over a hibernating WebSocket, apply it to their Device Copy, then replay their still-pending changes on top. When a client reconnects, it asks for everything after the last sequence number it has.
- **Resync.** The feed is kept for 30 days. A client whose last sequence number is older than that, and every client of a database that was just restored (ADR 0020), receives a `resync` event instead. It drops its Pending Changes for that database, telling the person which were dropped, and rebuilds the Device Copy from the Account in pages. CLI and MCP keep answering `database_restored` after a Restore, as they do today.
- **A refusal.** A refused change (`revision_conflict`, a permission, a limit) is taken out of the Device Copy and the person is told plainly, as the window does with a conflict today (PRODUCT principle "State is truthful").
- **Offline.** A connection lost for under about 30 seconds is invisible: changes wait as Pending Changes. Past that the device is Offline. It shows a quiet "Offline, read only" banner, takes no new edits, and sends the changes made before it went Offline once it is back. Two kinds of change are still taken Offline, because they only add and cannot conflict: a Task added through Quick Capture, and a finished Pomodoro Session. Both wait as Pending Changes.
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
