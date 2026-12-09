# Tasknotes — Specification, batch 5

**Status:** ready for implementation (owner, 2026-12-09).
**Source:** the owner's "Tasknotes Features" List: the seven small Tasks still Ready on 2026-12-09.
**Issue tracker:** `.scratch/tasknotes-batch-5/issues/`. Book: `progress/tasknotes-batch-5.md`.
**Delivery:** as in batch 4: one Draft PR per ticket with an AI review gate; merging to `main`, the single install build to /Applications, real data and cache removal each need the owner's "ya". One install build after every ticket is on `main`.

## Problem Statement

Using the batch-4 build, the owner found that a Tag's capitalisation cannot be corrected, that sorting by Priority or Difficulty still keeps every In Progress Task above every Ready one, that the Task right-click menu cannot set Difficulty or move a Task to another List, that a new Task's notes take neither images nor ⌘↩, and that the window forgets its size.

## Out of scope (owner, 2026-12-09)

Database Online per account, the website version, the Windows version and Assign Task to People. They depend on one another (the website and assignment need accounts and an online database), so they are designed together in their own `/grill-with-docs` round after batch 5.

## Owner decisions (2026-12-09)

- **Q1 — order:** the seven small items first as batch 5; the four large ones after it.
- **Q2 — Tag spelling:** a Tag stays one Tag whatever its capitalisation. Correcting its spelling on one Task corrects it on every Task that carries it.
- **Q3 — sorting:** sorting by Priority or Difficulty ignores the work-status groups: Very High comes first even when it is Ready.
- **Q4 — book draft approved:** Completed Tasks stay below the unfinished ones in those two sorts (they are hidden by default); only In Progress and Ready are mixed.

## Tickets, in working order

1. **Tag spelling can be corrected** — `issues/01-tag-spelling.md`.
2. **Priority and Difficulty sorts mix In Progress and Ready** — `issues/02-sort-across-status.md`.
3. **Right-click menu: Difficulty and Move to** — `issues/03-context-menu-difficulty-move.md`.
4. **A new Task's notes: images and ⌘↩** — `issues/04-new-task-notes.md`.
5. **The window remembers its size and place** — `issues/05-window-remembers-size.md`.

## User Stories

1. As the owner, when I change a Tag from "Admin TWin" to "Admin Twin" on a Task and save, the Tag reads "Admin Twin" on that Task and on every other Task carrying it, and the Tag filter shows the new spelling.
2. As the owner, when I sort by Priority, the Very High Tasks are on top whether they are In Progress or Ready; Completed Tasks stay below. The same for Difficulty with Very Hard on top.
3. As the owner, right-clicking a Task offers a Difficulty submenu (the five levels and No Difficulty, the current one ticked) and a Move to submenu listing every List, nested Lists indented under their parent, the Task's own List ticked.
4. As the owner, the notes of a Task I am adding take pasted, dropped or chosen images, like an open Task's notes, and ⌘↩ while typing those notes adds the Task.
5. As the owner, Tasknotes opens at the size and place I last left it; if that place is on a screen that is no longer connected, it opens centred on the main screen.

## Design decisions

- **Tag spelling (Q2).** The newest spelling a person saves for a Task becomes the Tag's spelling when that Task already carries the Tag in another capitalisation, or when no other Task carries it. Adding a Tag in a different capitalisation to a Task that lacks it, while other Tasks carry it, keeps the existing spelling (an AI writing "admin twin" never renames the owner's Tag behind their back). A rename is one transaction with an audit entry; the other Tasks keep their revisions (their own fields did not change) and the window reloads Tags after a save.
- **Sorting (Q3/Q4).** For the Priority and Difficulty sorts the order is: unfinished (In Progress and Ready together) before Completed; then the sort's level, highest first; then In Progress before Ready at the same level; then newest. Newest and Custom keep the three work-status groups. The window draws one unheaded block of unfinished Tasks, each row still showing its own status ring, then the Completed group. This replaces the fixed group order for these two sorts only: AGENTS.md, ADR 0006 and the MCP `task_list` description are updated, and a new ADR records the change.
- **Context menu (owner request).** The batch-3 decision that Difficulty and Lists stay in the open Task (Q20) is replaced. Move to uses the same move as the open Task's List picker; it lists active Lists only, never a Removed one; a Task shown in several Lists moves its home List as the open Task does. Choices are dimmed while the Task has unsaved edits, like the other menu choices.
- **New Task notes.** The composer's notes become the same editor as an open Task's notes. Images wait in the window until the Task is added; the Task and its images are written in one transaction, so a refused image leaves nothing behind and keeps the draft. ⌘↩ anywhere in the composer adds the Task; ↩ in the notes stays a new line.
- **Window.** Size and position of the main window are kept for the next launch, and full screen is not restored. A size below the window's minimum or a place off every screen falls back to the default.

## Test seams

- Core (Rust): Tag rename rules, sort order and paging cursors across mixed statuses, create-with-images atomicity.
- Window (Vitest + Testing Library): context-menu submenus, composer editor, ⌘↩, unheaded block.
- Native check on the installed build by the owner after the single install.
