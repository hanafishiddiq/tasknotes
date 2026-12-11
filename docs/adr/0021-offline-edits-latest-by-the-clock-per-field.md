# Offline edits: the latest by the clock wins, per field, and the other is kept

Status: accepted (2026-12-11, owner, Ticket 07 grilling); built in batch 6 Ticket 07 (2026-12-12), replacing ADR 0016's "Offline, read only".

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

## Implementation notes (Ticket 07, 2026-12-12)

- **Schema v35.** `field_clocks` holds, for each field of each item, when it was last edited, by whom, and at which feed sequence; `overwritten_versions` holds the kept values. Both are fed to every Device Copy. A field's clock is stamped by triggers, from the time and writer the command run puts in `feed_state`, whenever a command changes the field; every table's triggers name the changed fields to one view, `clock_stamp`, whose single trigger stamps them, so the schema every connection parses stays small. Snapshots carry the clocks; Overwritten Versions are kept apart, so a Restore never takes them away.
- **Fields.** A list in `tasknotes_core::overwritten` names each field and its columns: a Task's status, progress and Won't Do are one field, as are a Note's text and title. Each field has a policy: kept (an Overwritten Version), quiet (order, settings, "also in": the clock decides, nothing is kept), or private (Exclude from AI: private always wins). A Task's Tags are one field per Tag, merged as a set.
- **A device's change** carries `edited_at` (its clock plus its measured difference from the Account's), the fields it changed against what it read (the Device Copy works them out from the rows the change touched), its device name and, after a Restore, "keep as Overwritten". The Account runs the command on the current revision, then for each changed field whose clock moved since the change was read, by another writer, compares the two times: the later stands, the other is kept. A field the change did not mean to change is never set back. A change whose every field lost still succeeds, with notices saying so.
- **Items and names.** An edit to an item Removed elsewhere applies inside it and leaves it Removed; a List or Note Folder made or renamed into a name taken meanwhile gets the next free number ("Work 2"). Both come back as notices.
- **Writers.** A device writes as `device:<id>`, an Agent Key as `agent_key:<name>`; the CLI and MCP send no `edited_at`, keep their revision check, and stamp the Account's time.
- **The Account's clock** comes back in every outcome (`now`), which is how a device measures its difference.
- **Commands.** `bring_back_overwritten` (a new edit now, keeping what it replaces in turn), `dismiss_overwritten`, `undismiss_overwritten`; with `list_overwritten` and `count_overwritten`, for the person's own windows only. AI interfaces get `desktop_only`. Admin shows the count only.
- **After a Restore** (review of Ticket 07). A change read before it whose fields all keep no version of their own (Tags, order, "also in") is kept whole, as a "new" version made again on Bring back, so none goes without a way back. An image only adds and cannot conflict, so it is added rather than refused with `database_restored` (refused, the Mac would rebuild and send it again for ever); if its Task is gone it is refused and the person is told. Only the person's own interface may ask to keep a change: an AI interface that claims an edit time or "keep" is still told `database_restored`. Bringing back a field set as its columns writes the Audit Entry its own command would.
- **Found on the way.** An `INSERT … ON CONFLICT DO UPDATE` on a fed table broke inside a command, because the upsert overrides the feed triggers' own `INSERT OR IGNORE`: choosing a sort again, linking a Note again and showing a Task in a List again. They are an update, then an insert when there was no row.

