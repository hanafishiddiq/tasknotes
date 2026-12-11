# Offline edits: the latest by the clock wins, per field, and the other is kept

Status: accepted (2026-12-11, owner, Ticket 07 grilling); replaces ADR 0016's "Offline, read only" once batch 6 Ticket 07 is built. Until then the Mac app stays read only past the grace.

One Account is used by one person, so two edits of the same thing that did not see each other happen only when a device had no internet. Editing must not stop for that, and nothing typed may be lost. So a device takes every edit while Offline, as Pending Changes, and sends them when it is back. Where two edits meet, the edit made last by the clock wins, and the value it replaced is kept as an **Overwritten Version** the person can bring back.

## Decision

- **Per field.** Edits of different fields of one item both apply; only the same field edited in two places makes an Overwritten Version. A Note's body (and a Task's note) is one field, kept whole, never merged as text. Tags merge as a set (each add or remove counts alone). Order and settings follow the clock but keep no Overwritten Version; a move to another List or Folder keeps one.
- **Whose clock.** The device's clock when the edit was made, corrected by that device's difference from the Account's clock, measured when it last reached the Account. On a tie, the edit that reached the Account first wins.
- **Exceptions that are safer than the clock.**
  - Exclude from AI: private always wins. A Note opens to AI again only when the person opens it after seeing it is private; an attempt to open it otherwise is kept as an Overwritten Version.
  - The CLI and MCP keep their revision check: they are online, so the clock would always favour them, and an AI would overwrite an edit the person had just made without seeing it. They are refused with `revision_conflict` and read again, as today.
  - Bulk Changes are approved or declined only online.
- **Nothing is dropped.** A device back after the feed's 30 days rebuilds its copy and still sends its Pending Changes. After a Restore its Pending Changes are not applied, but each is kept as an Overwritten Version. Overwritten Versions are kept until the person dismisses them (Dismiss hides, and can be undone); AI interfaces never read them.

## Considered options

- **The whole item wins.** Simpler, but a title changed on the Mac would undo a priority changed on the phone. Rejected.
- **The first to reach the Account wins** (today's revision check, refusing the later one). It would refuse what a person typed on a plane, which is what the owner asked to avoid.
- **Merging Note text.** Two edits of one Note's body are rare for one person, and a wrong merge is worse than keeping both whole.

## Consequences

- The invariant "revision checks protect against concurrent edits" now holds for the CLI and MCP; a device's Pending Changes are decided by the clock instead.
- When Ticket 07 is built, the glossary's **Offline** and **Pending Change** and ADR 0016's Offline rule change with it.
