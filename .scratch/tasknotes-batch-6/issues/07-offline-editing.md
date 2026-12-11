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

## Questions for the spec

- Whether the clock rule applies to the whole item or to each field. For example, a title changed on one device and a note on the other: does one of them lose?
- Devices' clocks drift, so whose time decides: the device's clock when edited, corrected by the Account's time when it last reached it?
- What a lost version holds (the fields it changed, the time, the device), and what "bring it back" does: a new change made now, with its own revision.
- Removed and restored items, moves between Lists, the order of Tasks, Progress Entries and Pomodoro Sessions. Some of these only add, so they never conflict.
- How long lost versions are kept, and whether the website shows them too.
