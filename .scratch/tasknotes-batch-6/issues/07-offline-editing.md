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

## Questions for the spec

- Whether the clock rule applies to the whole item or to each field. For example, a title changed on one device and a note on the other: does one of them lose?
- Devices' clocks drift, so whose time decides: the device's clock when edited, corrected by the Account's time when it last reached it?
- What a lost version holds (the fields it changed, the time, the device), and what "bring it back" does: a new change made now, with its own revision.
- Removed and restored items, moves between Lists, the order of Tasks, Progress Entries and Pomodoro Sessions. Some of these only add, so they never conflict.
- How long lost versions are kept, and whether the website shows them too.
