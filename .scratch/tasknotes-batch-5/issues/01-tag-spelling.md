# 01: Tag spelling can be corrected

**What to build:** Saving a Task whose Tag differs from the stored one only in capitalisation ("Admin TWin" → "Admin Twin") is a change, not "unchanged": the Tag takes the new spelling on every Task that carries it (spec Q2, design decision "Tag spelling").

**Blocked by:** None

**Status:** ready-for-agent

**Implementation:** Draft PR #65 (`feat/batch5-tag-spelling`), awaiting the owner's merge approval

## Acceptance criteria

- [ ] Core: a case-only Tag change on a Task saves (revision +1, audit entry) and renames the Tag everywhere; the owner's screenshot case is a test.
- [ ] Core: adding a Tag in another capitalisation to a Task without it keeps the existing spelling while other Tasks carry it; takes the new spelling when none does.
- [ ] Core: Tag filter, search and export show the new spelling; foreign keys stay valid (`PRAGMA foreign_key_check` empty).
- [ ] Window: Save is enabled for a case-only change and the row, chips and Tag filter show the new spelling after it; no "Save tags and deadline before…" warning is left behind.
- [ ] CLI and MCP get the same behaviour through the core (one test each).
