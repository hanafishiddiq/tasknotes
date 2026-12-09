# Shared Lists, with one Assignee per Task

Status: accepted (2026-12-09, batch 6 design, owner decisions Q7, Q12, Q14, Q15); not built yet.

The owner asked to "Assign Task to People". Each Account has its own database (ADR 0015), so assigning needs a way for one Account to see another's Tasks. The owner chose shared Lists, as in TickTick (Q7), over sharing single Tasks.

## Decision

- **Where it lives.** A Shared List and its Tasks stay in the Owner's database. Members reach them through the Owner's Durable Object. The core checks the Member's Account and role on every write, and a Member's Device Copy keeps the Shared Lists it belongs to beside its own Account's data.
- **Sharing.** The Owner shares by email.
  - If an Account with that email exists, it becomes a Member at once.
  - Otherwise the share waits until that person signs up, which counts against the Sign-up Limit like any sign-up.
  - Members see Shared Lists under "Shared with me" in the sidebar.
  - Any List of the Owner's can be shared, a Sub-List included (it then shows at the top of "Shared with me"), except Inbox and a List in Removed. A List holding Tasks that are Also In other Lists cannot be shared until they are taken out of those Lists; the refusal says how many.
- **Roles (Q12).**
  - **Members** add, edit, complete, reopen and assign Tasks; move Tasks to Removed and restore them; write Progress; edit Subtasks; and drag the Custom Order, which is one order for everyone.
  - **Only the Owner** renames, styles, moves or removes the List and adds or removes Members.
  - A Member may leave. Removing a Member, or a Member leaving, leaves their Tasks with no Assignee.
  - An image a Member adds to a shared Task is stored with the Owner's data and counts against the Owner's quota.
- **Assignee (Q14).** A Task in a Shared List has at most one Assignee: the Owner or a Member.
  - "Assigned to me" gathers every active Task, from any List the Account sees, whose Assignee is that Account, with a count of the unfinished ones.
  - Being assigned by someone else raises a desktop notification. There is no email in this batch.
  - Tasks in Lists that are not shared have no Assignee.
- **Notes stay private (Q15).** A Task's own notes, with their images, its Subtasks and its Progress are part of the Task and are shared. A Note linked to the Task is visible only in the Account that owns the Note.
- **Kept simple in this batch:**
  - Sub-Lists of a Shared List are not shared, matching the glossary: a Sub-List shares nothing with the List around it.
  - A Task in a Shared List cannot be Also In another List, and no Task can be Also In a Shared List. Also In would cross two Accounts' databases (ADR 0013).
  - Only the Owner moves Tasks between their own Lists and their Shared List, since both are in one database. A Task moved out of the Shared List loses its Assignee. A Member creates Tasks in the Shared List directly and cannot move them out.
- **History.** Progress Entries and Audit Entries record who acted. The window says "Rina · Completed" where it says "Completed" today.
- **Containers.** Removing a Shared List hides it, and its Tasks, from Members exactly as the container rule hides them from the Owner (ADR 0002). Restoring it brings them back.
- **Export.** An Account's export holds its own database, including the Shared Lists it owns, and never another Account's.

## Custom Order in a Shared List (amends ADR 0010)

Positions are one order for everyone, so a drag or a CLI/MCP move by any Member moves the Task for all. As ADR 0010 says, a drag made under another sort first rewrites the List's Custom Order from the order that person was shown, then moves the Task. Both happen in the Owner's database, in one transaction. The person's own sort for that List then switches to Custom: a viewing preference, written to their own Account right after, unaudited. If that second write fails, only that person's view differs. The order is never half-written. A Member's sort choices never change what other Members see; only the shared positions do.

## Consequences

The core gains an actor (Account and role) on every command, and a membership table in the Owner's database. A directory, kept by the Worker, maps a Member to the Shared Lists they belong to. Sort choices stay per person (ADR 0010's `view_sorts` lives in each Account), while Custom Order positions are shared. The rules hold the same for the website, the apps, the CLI and MCP, because they are checked in the core.
