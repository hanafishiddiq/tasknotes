# 04: A new Task's notes — images and ⌘↩

**What to build:** The composer's notes become the open Task's notes editor, taking pasted, dropped or chosen images; ⌘↩ anywhere in the composer adds the Task (spec story 4, design decision "New Task notes").

**Blocked by:** None

**Status:** ready-for-agent

**Implementation:** Draft PR #69 (`feat/batch5-new-task-notes`), awaiting the owner's merge approval

## Acceptance criteria

- [ ] Core: create a Task with images in one transaction; a refused image (kind, size, signature) creates nothing; image references in the notes point at the stored images.
- [ ] Window: images show in the composer before the Task exists; Add task waits for nothing and keeps the draft on failure.
- [ ] ⌘↩ in the title or the notes adds the Task; ↩ in the notes is a new line.
- [ ] The new Task opens with its images drawn; export carries them.
- [ ] Quick Capture (menu bar) keeps working.
