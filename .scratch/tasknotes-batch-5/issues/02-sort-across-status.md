# 02: Priority and Difficulty sorts mix In Progress and Ready

**What to build:** Sorting by Priority (or Difficulty) puts the highest level first across In Progress and Ready together; Completed stays below (spec Q3/Q4, design decision "Sorting").

**Blocked by:** None

**Status:** ready-for-agent

**Implementation:** Draft PR #66 (`feat/batch5-sort-across-status`), awaiting the owner's merge approval

## Acceptance criteria

- [ ] Core: order = unfinished before Completed, level highest first, In Progress before Ready at the same level, then newest; paging cursors return every Task exactly once across pages.
- [ ] Core: an index serves the new order (no temporary B-tree in `EXPLAIN QUERY PLAN`); bench numbers recorded before and after.
- [ ] Window: one unheaded block of unfinished Tasks then the Completed group; Show Completed, the new-Task mark and focus-after-check still work; dragging still switches the List to Custom.
- [ ] Newest and Custom keep the three groups.
- [ ] AGENTS.md invariant, ADR 0006, a new ADR, GLOSSARY and the MCP `task_list` description updated.
