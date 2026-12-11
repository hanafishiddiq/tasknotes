# 07: Editing while Offline

**What to build:** every edit is taken while Offline, as a Pending Change, and sent when the device is back. When the same item was changed elsewhere meanwhile, the change edited last by the clock wins, and the other version is kept in a Conflicts section in Settings, where the person can look at it and bring it back.

**Blocked by:** 03 (Device Copy and Pending Changes). Planned after the first deploy (owner, 2026-12-11).

**Status:** ready-for-agent. Grilled with the owner on 2026-12-11 (ADR 0021) and specified on 2026-12-12 (Spec below). The install build and the deploy each need the owner's "ya".

**Implementation:** built on `feat/batch6-07-offline-editing` (2026-12-12), Draft PR against `main`; merging, the install build and the deploy each need the owner's "ya". The Overwritten section lives in Settings as "Overwritten" (the glossary's term), not "Conflicts".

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

## Spec (`/to-spec`, 2026-12-12)

Test seams agreed with the owner on 2026-12-12 ("Ya, tiga titik itu"): the core command on both backends first, then the Mac client in-process, then the window with the test transport, plus one end-to-end check through the local Worker.

### Problem Statement

Tasknotes answers from a Device Copy, but once the Mac has been without the Account for 30 seconds it turns read only. On a plane, on a train or when the Wi-Fi drops, the owner can add a Task and record a Pomodoro Session, but cannot rename a Task, tick a Subtask, write in a Note, move anything, or remove it. What they type has nowhere to go. And when a Mac is away for more than 30 days, or the Account is restored meanwhile, the few Pending Changes it held are dropped, with only a notice saying so.

### Solution

The Mac takes every edit while Offline, as it does online, and sends it when it is back. Edits rarely meet, since one person uses one Account; when the same field was edited in two places that did not see each other, the edit made last by the clock wins, and the value it replaced is kept as an Overwritten Version. Settings gains an "Overwritten" section listing them, each with what it was, when, and who wrote it, and the owner can bring one back or dismiss it. A few things stay safer than the clock: a Note made private stays private, Claude and the CLI are still refused when they read stale data, and Bulk Changes are decided only online. Nothing the owner typed is dropped without a way back.

### User Stories

1. As the owner, I want to edit Tasks while Offline, so that losing the internet never stops my work.
2. As the owner, I want to write in a Note while Offline, so that I can keep notes on a plane.
3. As the owner, I want to tick, add, rename, move and remove Subtasks while Offline, so that my checklists keep up with me.
4. As the owner, I want to change a Task's status, priority, difficulty, progress, due date and tags while Offline, so that the Task view stays truthful.
5. As the owner, I want to move Tasks between Lists and reorder them while Offline, so that I can organize on the go.
6. As the owner, I want to create, rename, nest, style, reorder and remove Lists and Note Folders while Offline, so that organizing does not wait for a connection.
7. As the owner, I want to remove and restore items while Offline, so that Removed behaves the same everywhere.
8. As the owner, I want to add images to a Task while Offline, so that a screenshot I take on the road is not lost.
9. As the owner, I want a new Task with pasted images to be taken while Offline, so that Quick Capture never refuses me.
10. As the owner, I want my Offline edits to show at once from the Device Copy, so that the app feels the same as online.
11. As the owner, I want my Offline edits sent automatically, oldest first, once the Mac is back, so that I do nothing extra.
12. As the owner, I want a quiet banner that says "Offline — your changes are sent when you're back" with how many are waiting, so that I know where I stand.
13. As the owner, I want edits of different fields of the same item made in two places to both apply, so that a title changed on the Mac does not undo a priority changed on the phone.
14. As the owner, I want the same field edited in two places to be decided by which edit I made last by the clock, so that my latest intention wins even if it arrives later.
15. As the owner, I want my Mac's wrong clock not to decide wrongly, so that the time is corrected by the difference measured against the Account.
16. As the owner, I want a tie decided by which edit reached the Account first, so that the result is always the same on every device.
17. As the owner, I want the value that lost to be kept as an Overwritten Version, so that nothing I typed disappears.
18. As the owner, I want a Note body that lost to be kept whole, never merged as text, so that I never get a garbled Note.
19. As the owner, I want tags added on two devices to both stay, so that tagging never loses a tag.
20. As the owner, I want a tag added in one place and removed in another to go by the clock, so that the latest choice wins.
21. As the owner, I want to be told once, quietly, when an edit of mine was overwritten, so that I can look if I care.
22. As the owner, I want the "Overwritten" section in Settings to show a count while any is not dismissed, so that I can find them later.
23. As the owner, I want each Overwritten Version to show the item, the field, the value, when it was edited and who wrote it (which device, Agent Key or Member), so that I can judge it.
24. As the owner, I want to bring an Overwritten Version back, so that I can undo the clock's choice.
25. As the owner, I want bringing one back to keep the value it replaces as an Overwritten Version in turn, so that I can change my mind again.
26. As the owner, I want to dismiss an Overwritten Version, so that the list stays short.
27. As the owner, I want to see dismissed ones again and undo a dismiss, so that dismissing never deletes anything.
28. As the owner, I want Overwritten Versions kept until I dismiss them, so that none vanishes on a timer.
29. As the owner, I want an edit to an item Removed elsewhere to be kept inside it, and to be told where to find it, so that my words are not hidden without a word.
30. As the owner, I want a Task added Offline to a List Removed elsewhere to go into that List and to be told, so that nothing moves silently to the Inbox.
31. As the owner, I want order changes to follow the clock without filling the Overwritten list, so that dragging things around makes no noise.
32. As the owner, I want a move to another List or Folder that lost to be kept as an Overwritten Version, so that I can put the item back where I wanted it.
33. As the owner, I want every Progress Entry and Pomodoro Session from every device kept, so that my history is complete.
34. As the owner, I want a Task's current progress and status to follow the clock, so that the latest state wins.
35. As the owner, I want two Lists or Note Folders made with the same name to both stay, the later one named "Work 2", and to be told, so that nothing merges silently.
36. As the owner, I want a Note I made private to stay private even if an older-thinking device tries to open it to AI, so that Claude never reads my diary by accident.
37. As the owner, I want such an attempt kept as an Overwritten Version, so that I can open the Note to AI on purpose if I meant to.
38. As the owner, I want Claude and the CLI still refused when they changed something they had not seen the latest of, so that an AI never overwrites what I just did.
39. As the owner, I want an edit Claude made to meet my later-arriving Offline edit by the clock, so that the rule is one for every writer.
40. As the owner, I want Approve and Decline of a Bulk Change off while Offline, with the reason, so that a stale preview is never applied.
41. As the owner, I want Overwritten Versions never readable by AI interfaces, so that a private value that lost never leaks.
42. As the owner, I want a Mac that was away more than 30 days to rebuild its copy and still send its Pending Changes, so that a long trip loses nothing.
43. As the owner, I want Pending Changes made before a Restore kept as Overwritten Versions instead of applied, so that the Restore does what I chose and my edits can still come back.
44. As the owner, I want Pending Changes to survive quitting the app, a restart, and signing out and in to the same Account, so that they are sent eventually.
45. As the owner, I want a refusal for a permission or a limit to be told plainly as today, so that what is refused stays clear.
46. As the owner, I want Overwritten Versions to count toward my Account's storage, so that the quota stays honest.
47. As the owner, I want the same "Overwritten" section on the website when it ships, so that every device shows the same thing.
48. As the owner, I want Windows to follow the same rules when it ships, so that I learn them once.
49. As an AI agent using MCP, I want `revision_conflict` exactly as today, so that my instructions stay valid.
50. As the Operator, I want Overwritten Versions to carry no content into Admin, so that Admin stays content-free.

### Implementation Decisions

- **The rule lives in the core.** The Account's Durable Object and the Device Copy run the same command; the clock rule, Overwritten Versions and the exceptions are decided inside the core's command run, never in the Worker or the window. The Device Copy predicts the same result, and the feed corrects it as today.
- **The envelope gains the edit's time and the writer.** A Pending Change carries `edited_at`: the device's clock when the edit was made (the copy already keeps it) corrected by the device's clock difference from the Account. The Worker adds the Account's time to every answer; the client measures the difference from each answer (half the round trip) and keeps the latest one per Account. An edit made while the difference is still unknown uses the last one kept. The CLI and MCP send none: their edits take the Account's time. The writer is named from the interface, the device (the device id in `client_change_id`, with the device's name the Mac reports at sign-in), the Agent Key, or later a Member.
- **Field clocks.** The Account keeps, for every item field that can be edited, the time and writer of its last edit. A new table, fed to Device Copies like the data tables, schema v35. Fields are named per command argument: a command already names the fields it changes (title, note, status, priority, difficulty, progress, due date, tags, List, position, removed, style, name, pinned, private, a Subtask's text and done).
- **Deciding a device's change.** When the revision the change read is current, it applies as today and stamps its field clocks. When it is stale, each field it changes is decided alone: its `edited_at` against the field's clock. Newer, it applies, and the value it replaces becomes an Overwritten Version; older, it does not apply, and its own value becomes an Overwritten Version. A change whose every field lost still succeeds (the outcome says which fields were kept aside), so it is not a refusal and is not rolled back as one.
- **Exceptions.**
  - Private always wins: making a Note shared again applies only when the change read the Note after its latest "private"; otherwise it is kept as an Overwritten Version.
  - CLI and MCP keep `revision_conflict` on a stale revision, unchanged.
  - Approve and Decline of a Bulk Change are refused Offline by the client, with the reason.
  - Tags travel as the tags added and removed against what the device read, and merge on the Account; tags make no Overwritten Version.
  - Order makes no Overwritten Version; a move to another List or Folder does.
  - Settings (time zone, view sort) follow the clock with no Overwritten Version.
  - A name that clashes among siblings when a List or Note Folder is made or renamed by a device's change gets the next free number ("Work 2"), and the outcome says so for the notice.
  - Removed is a field: an edit to a Removed item applies and the item stays Removed; the outcome says so for the notice.
- **Overwritten Versions.** A new table in the Account, fed to Device Copies: id, the item's kind and id, the field, the value, when it was edited and who wrote it, when it was overwritten, and when it was dismissed (if it was). New commands: bring one back (a new edit now, through the same rule, so the value it replaces is kept in turn), dismiss, and undismiss. They are commands for the desktop and the web only; AI interfaces have no tool for them and the AI read paths never include them. Their size counts toward the quota. Admin shows only counts.
- **Long Offline.** A `resync` caused by the feed's 30 days no longer drops Pending Changes: the copy rebuilds, then replays and sends them, decided by the rule. A `resync` caused by a Restore sends each Pending Change as "keep as Overwritten" instead of applying it, so it is listed on every device.
- **The client.** Offline admits every kind of change except Bulk Change decisions; images added Offline keep their bytes in the Pending Change, as today online, and upload when it is back. The banner and its count change; the notices "overwritten", "kept in a Removed item" and "renamed to avoid a clash" are added to the existing notice list. Pending Changes stay in the Account's copy folder across a sign-out.
- **The window.** Settings gains an "Overwritten" section behind the transport seam (list, Bring back, Dismiss, Show dismissed, Undismiss), with a count. The Bulk Change approval controls are off while Offline.
- **Docs that change when it lands.** The glossary's Offline and Pending Change, ADR 0016's Offline rule and implementation notes, ADR 0021's implementation section, and the MCP server instructions only if their wording about revisions changes (it should not).

### Testing Decisions

- Good tests check what a person or an AI sees through a seam (the outcome of a command, the rows on a copy, the window's text and controls), never internal tables or call order.
- **The core command (primary).** Scenarios in the core's command tests, and the same scenarios added to the conformance scenario so they run on a file and inside a Durable Object (DO harness). Time is given through `edited_at` and an injectable Account time, following the existing `*_at(now)` functions. Cover: different fields both apply; the same field by the clock both ways; a tie; a Note body whole; tags merge; order with no Overwritten Version; a move with one; private always wins; CLI/MCP still refused; a Removed item; a clashing name; bring back, dismiss, undismiss; restore-time "keep as Overwritten"; the AI read paths never return Overwritten Versions. Prior art: the command and feed tests, `restore_twice`, `note_privacy`, the conformance scenario.
- **The Mac client in-process.** The session tests with the in-process remote and the simulated network (cut and restore), with a faked clock for the device and the Account. Cover: every kind of edit taken Offline and sent later in order; the clock difference corrects a skewed device; Offline past 30 days keeps and sends; a Restore turns Pending Changes into Overwritten Versions; Pending Changes survive a restart; images Offline upload later; Bulk Change decisions refused Offline. Prior art: the existing Offline, refused-change and dropped-on-restore session tests.
- **The window.** With the test transport and faked events: the banner text and count; the Overwritten section (list, count, Bring back, Dismiss, Show dismissed, Undismiss); each new notice; Bulk Change buttons off Offline. Prior art: the account tests and the data-settings tests.
- **End to end, once.** One client test against the local Worker (`wrangler dev`, fake Google): two copies, one cut off, the same field edited on both, the later by the clock wins after the cut-off copy returns, and both copies list the Overwritten Version. Prior art: the client's online tests driven by the Worker's desktop suite.
- **Every crate** is tested after the core change (core, client, CLI, MCP, bench, Tauri, Worker, DO harness), with fmt and clippy native and wasm; synthetic data only.

### Out of Scope

- Offline editing on the website (comes with Ticket 04, and only if its copy persists in the browser) and on Windows (Ticket 06, from the same core).
- Members and Shared Lists (Ticket 05): the writer field leaves room for a Member, nothing more.
- Merging Note text, and any per-character conflict handling.
- Automatic deletion of Overwritten Versions; any purge needs the owner's own decision.
- AI access to Overwritten Versions.
- Changing how CLI and MCP handle revisions.
- The install build and the deploy, each needing the owner's "ya".

### Further Notes

- Decisions: ADR 0021 and the grilling rounds above; glossary: Overwritten Version.
- Schema v35 is the first after Snapshots began carrying schemas; Ticket 08's bring-forward covers it, and the v33 fixture tests must keep passing.
- One person, one Account: the clock rule is kept simple on purpose. Shared Lists may need more later, recorded when Ticket 05 is grilled.
