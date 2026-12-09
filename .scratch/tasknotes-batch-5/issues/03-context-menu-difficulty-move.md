# 03: Right-click menu — Difficulty and Move to

**What to build:** The Task right-click menu gains a Difficulty submenu (five levels and No Difficulty) and a Move to submenu listing every active List as a tree (spec story 3, design decision "Context menu").

**Blocked by:** None

**Status:** ready-for-agent

**Implementation:** Draft PR #67 (`feat/batch5-context-menu`), awaiting the owner's merge approval

## Acceptance criteria

- [ ] Difficulty submenu: current level ticked; choosing one is the open Task's Difficulty change (Undo as there).
- [ ] Move to submenu: every active List, nested ones indented under their parent, the Task's own List ticked and inert; Removed Lists never appear; long names end in "…" with the full name on hover.
- [ ] Moving a Task shown in several Lists moves its home List as the open Task's picker does.
- [ ] Keyboard: arrows open and walk both submenus like Priority; both are dimmed while the Task has unsaved edits.
- [ ] Batch-3 Q20 note updated in the batch-3 spec.
