# 05: The window remembers its size and place

**What to build:** Tasknotes opens at the size and position its main window had when last closed or quit (spec story 5, design decision "Window").

**Blocked by:** None

**Status:** ready-for-agent

**Implementation:** Draft PR #68 (`feat/batch5-window-state`), awaiting the owner's merge approval

## Acceptance criteria

- [ ] Size and position saved on move/resize and quit, restored at launch; full screen not restored.
- [ ] A saved place off every connected screen, or smaller than the minimum, falls back to centred default.
- [ ] Hiding to the menu bar and showing again keeps the place.
- [ ] Checked on a native build (screenshot of before quit and after relaunch).
