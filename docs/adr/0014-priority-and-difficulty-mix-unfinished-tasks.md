# The Priority and Difficulty sorts mix In Progress and Ready

Status: accepted (2026-12-09, batch 5, owner decisions Q3/Q4)

Until batch 5 every sort kept the three work-status groups, In Progress → Ready → Completed, and sorted inside each (ADR 0006, ADR 0010). The owner found that sorting by Priority still put a Low In Progress Task above a Very High Ready one, and asked that Very High come first whatever the status.

**Decision.** Sorting by Priority or Difficulty orders unfinished Tasks (In Progress and Ready together) by the level, highest first; at the same level In Progress comes before Ready, then the newest, the id settling ties. Completed Tasks (Won't Do included) stay below every unfinished one, in the same order among themselves. Newest and Custom keep the three groups as before. The desktop, CLI and MCP read the one order the core gives, so the rule holds everywhere.

**Storage (schema v28).** Two indexes, `tasks_open_priority_order` and `tasks_open_difficulty_order`, lead with "Completed or not", then the level, then the work-status rank, created time and id, so a page is still read from an index with no sort of its own. The group-first indexes of v4 and v17 serve nothing any more and are dropped. No row changes; upgrading only rebuilds indexes. A paging cursor still carries the status, level, time and id it carried before, so cursors keep their shape.

**The window.** Under these two sorts the unfinished Tasks show as one block with no visible heading (each row keeps its status ring and pill), then the Completed group with its heading. The block still has a heading for screen readers, "Unfinished N", so headings keep their order. A drag still moves a Task only among Tasks of its own status (a drop that keeps its place among them sends nothing) and switches the List to Custom, which shows the groups again: a Custom Order started from a mixed sort keeps each group in the order the sort gave it (ADR 0010).

**Consequences.** The fixed group order of AGENTS.md now holds for Newest and Custom only, and ADR 0006's "started work always on top" holds there too, not under Priority or Difficulty (a started Task still never goes back to Ready on its own). The status of a Task no longer decides where it shows under Priority or Difficulty, so a status change there may leave a row in place. Rejected: mixing Completed too, because it is hidden by default and would push finished work between open work when shown.
