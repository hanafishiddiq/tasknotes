# 07: Editing while Offline

**What to build:** every edit is taken while Offline, as a Pending Change, and sent when the device is back. When the same item was changed elsewhere meanwhile, the change edited last by the clock wins, and the other version is kept in a Conflicts section in Settings, where the person can look at it and bring it back.

**Blocked by:** 03 (Device Copy and Pending Changes). Planned after the first deploy (owner, 2026-12-11).

**Status:** needs-triage. The owner made the product decisions below; the spec, test seams and the conflict rules per field still go through `/grill-with-docs` and `/to-spec` before it is ready-for-agent.

**Implementation:** not started

## The owner's decisions (2026-12-11)

- One Account is used by one person, so a conflict is rare: it happens only when one of their devices had no internet. Editing must not stop for it.
- "The latest" is the version **edited last by the clock**, even when it reaches the Account later. It is not the version that reached the Account first.
- The version that loses is not thrown away. It goes into a section of its own, likely in Settings, where the person can see it.
- This replaces ADR 0016's "Offline, read only" rule once built. Until then the Mac app stays read only past 30 s Offline, with Quick Capture and finished Pomodoro Sessions taken (Ticket 03).

## Grilling, round 1 (owner, 2026-12-11: "ya semua")

- **Per field, not per item.** Edits of different fields of one item both apply. Only the same field edited in two places, neither seeing the other, makes an Overwritten Version. A Note's body (and a Task's note) is one field: the later one wins whole, and the other is kept whole, with no merging of text. A position (order, which List) and Removed are fields too.
- **Whose clock.** Each edit carries the device's clock when it was made, corrected by the difference between that device's clock and the Account's, measured when it last reached the Account. On a tie, the edit that reached the Account first wins.
- **One rule for every writer.** The Mac, Windows, the website, the CLI and MCP (an Agent Key) and, with Ticket 05, Members. An Overwritten Version names who wrote it.
- **The name and the place.** Overwritten Version, listed in an "Overwritten" section in Settings: the item, the field, the value, when it was edited and by whom.
- **Kept until dismissed.** Dismiss hides one and can be undone; nothing is deleted automatically.
- **Long Offline and Restore.** A device back after the feed's 30 days rebuilds its copy and then still sends its Pending Changes, decided by the clock rule. After a Restore, Pending Changes are not applied (the Restore was the person's choice to go back), but each is kept as an Overwritten Version, so it can be brought back. Nothing a person typed is dropped without a way back.

## Grilling, round 2 (owner, 2026-12-11: "ya semua")

- **Being told.** The device that sees an edit of its own overwritten shows one quiet notice ("1 edit was overwritten — see Settings › Overwritten"), and the section carries a count while any is not dismissed.
- **Bring back** is a new edit made now; the value it replaces becomes an Overwritten Version in turn, so it can be undone.
- **An edit to an item Removed elsewhere** applies: the item stays Removed with the new value, and the person is told once where to find it. A Task added Offline to a List Removed elsewhere goes into that List, hidden with it, and the person is told; it is not moved to the Inbox.
- **Order** (of Tasks, Lists, Note Folders, Subtasks) follows the clock rule but keeps no Overwritten Version. Moving to another List or Folder does keep one.
- **Bulk Changes** are approved or declined only online; Offline the buttons are off, with the reason.
- **Progress.** Progress Entries and Pomodoro Sessions only add, so all are kept. A Task's current progress and status follow the clock rule.
- **Images** can be added Offline: the bytes wait on the device with the Pending Change, shown from there, and are uploaded once it is back.
- **Decided by the agent (owner saw them):** the banner reads "Offline — your changes are sent when you're back" with the count of Pending Changes; the CLI and MCP keep no Device Copy, so their edits carry the Account's clock; Windows follows from the core; the website gets Offline editing with Ticket 04, and only if its copy persists in the browser (OPFS), since an in-memory copy would lose edits when the tab closes.

## Grilling, round 3 (owner, 2026-12-11: "ya semua")

- **Private always wins.** Exclude from AI is never undone by the clock: a Note opens to AI again only when the person opens it after seeing it private. A clock-later attempt to open it is kept as an Overwritten Version.
- **The CLI and MCP keep the revision check.** They are refused with `revision_conflict` and read again, so an AI never overwrites an edit it has not seen. The clock rule decides a device's Pending Changes; an AI edit that was accepted still meets later-arriving Pending Changes by the clock.
- **Tags merge as a set.** Each add or remove counts alone; the same tag added in one place and removed in another goes by the clock. Tags make no Overwritten Version.
- **Clashing names.** Two Lists (or Note Folders) made with the same name among siblings both stay; the one that arrives later is named "Work 2", and the person is told once.
- **Decided by the agent (owner saw them):** AI interfaces never read Overwritten Versions; Subtasks, Note links and Pin follow the per-field rule; settings (time zone, view sort) are like order, the latest wins with no Overwritten Version.

## Grilling done (2026-12-11)

Every question above is answered, recorded in ADR 0021. The owner confirmed the summary as the shared understanding ("Ya, sudah pas"). Also decided by the agent: Overwritten Versions count toward the Account's storage; Pending Changes stay on the device across a sign-out and sign-in to the same Account and are sent once it is signed in again; the website shows the same "Overwritten" section, since Settings is shared (Ticket 04). Next: `/to-spec` (test seams, per-command rules), then ready-for-agent.

## Questions for the spec (answered above)

- Whether the clock rule applies to the whole item or to each field. For example, a title changed on one device and a note on the other: does one of them lose?
- Devices' clocks drift, so whose time decides: the device's clock when edited, corrected by the Account's time when it last reached it?
- What a lost version holds (the fields it changed, the time, the device), and what "bring it back" does: a new change made now, with its own revision.
- Removed and restored items, moves between Lists, the order of Tasks, Progress Entries and Pomodoro Sessions. Some of these only add, so they never conflict.
- How long lost versions are kept, and whether the website shows them too.
