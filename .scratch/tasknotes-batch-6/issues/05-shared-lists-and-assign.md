# 05: Shared Lists and Assign

**What to build:** An Owner shares a List by email. Members work on its Tasks, and each Task can have one Assignee, with "Assigned to me", a badge and desktop notifications. This is the "Assign Task to People" Task (spec: Shared Lists and Assign; ADR 0019).

**Blocked by:** 04

**Status:** ready-for-agent

**Implementation:** not started

## Acceptance criteria

- [ ] **Core: membership and roles.**
  - A membership table lives in the Owner's database, and every command carries an actor (Account and role).
  - Members can do exactly the actions ADR 0019 lists, and only the Owner can do the rest. Refusals use a new `not_allowed` code; one test per action and role.
- [ ] **Sharing.**
  - Any List except Inbox and a List in Removed can be shared, a Sub-List included. A List whose Tasks are Also In other Lists is refused with how many, until they are taken out.
  - The Owner shares by email. An existing Account becomes a Member at once; otherwise the share waits for that sign-up.
  - The Directory maps each Member to their Shared Lists.
  - The Owner removes Members; a Member leaves. Either way that person's Assignee marks are cleared.
- [ ] **Clients.**
  - "Shared with me" lists Shared Lists in the sidebar, and a Member's Device Copy follows each Owner's feed.
  - Shared Lists show the Members' faces or initials, and history rows show who acted ("Rina · Completed").
- [ ] **Assignee.**
  - One per Task in a Shared List (Owner or a Member), set from the open Task, the right-click menu, and AI (`task_assign`, plus an `assignee` filter on `task_list`).
  - "Assigned to me" gathers active Tasks across own and Shared Lists, with an unfinished count badge.
  - Being assigned by someone else raises a desktop notification on the Mac (Windows: Ticket 06).
- [ ] **Custom Order** is shared: a drag (or CLI/MCP move) under another sort rewrites the order and moves the Task in the Owner's database in one transaction, then switches that person's own sort to Custom (ADR 0019, amending ADR 0010). Tests: two Members, one drags under Priority, the other sees the new order and keeps their own sort.
- [ ] **Images and Bulk Changes.** A Member's image goes to the Owner's R2 prefix and quota. A Bulk Change covers one database; a Member's agent's request on a Shared List waits in the Owner's database and is approved by that Member; one spanning two databases is refused.
- [ ] **Limits of this batch:**
  - Sub-Lists of a Shared List are not shared.
  - No Also In into or out of a Shared List: the menu hides it, and the core refuses it with a clear code.
  - Only the Owner moves Tasks between their Lists and their Shared List; a Task moved out loses its Assignee.
  - Linked Notes stay invisible to other Accounts, and their AI.
- [ ] **Containers.** Removing a Shared List hides it from Members, and restoring it brings it back. Account Deletion of an Owner (Ticket 02) lists the Members who would lose it.
- [ ] **Exports** of a Member never include another Account's Lists. Exports of the Owner include their Shared Lists with memberships.
- [ ] **End to end with two synthetic Accounts:** share, assign, complete on one, seen on the other within 1 s; remove the Member, and the Assignee is cleared.

## Comments
