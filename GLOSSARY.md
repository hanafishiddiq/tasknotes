# Tasknotes

Language shared by the task manager, notes editor, desktop UI, and AI integration.

## Language

**Task**:
A unit of work with a title, optional description (its notes: Markdown that may hold images, ADR 0012), work status, priority, and progress.

**List**:
An organizational collection of tasks. A task can be kept in the default Inbox when no other list is chosen. A List can contain other Lists, at most five levels deep; a List shows only its own Tasks, never those of the Lists inside it. Like Note Folders, sibling names are unique ignoring case (the top-level Lists are siblings of each other), so two Lists in different parents may share a name and are told apart by their path, "Work › Reports".

**Also In**:
A List a Task is also shown in besides its own (ADR 0013). It is the same Task there: one change shows in every List, and each List keeps its own Custom Order for it. Taking it out of a List it is also in leaves it in the others.
_Avoid_: Copy, duplicate, shortcut.

**Sub-List**:
A List placed inside another List, used only to group Lists; it shares nothing with the List around it.
_Avoid_: Child task, Subtask (a Subtask is a checklist item inside a Task).

**Subtask**:
One item of a Task's checklist: a text of up to 10,000 characters that is done or not, never a Task of its own (no status, priority or progress). The Task shows how many are done ("2/5"); its Progress stays the person's own. Removing a Subtask is reversible (ADR 0011).
_Avoid_: Child task, Checklist Task.

**Inbox**:
The default list for tasks that have not been organized into another list. Inbox always stays at the top level and never contains other Lists.

**Ready**:
A Task that is not being worked on: not yet started, or set back by the person to start later, when it keeps the progress it had (ADR 0006). Nothing moves a Task to Ready on its own.
_Avoid_: Paused, Pending.

**In Progress**:
A Task that has been started but is not yet Completed, including when temporarily inactive, until the person sets it back to Ready.

**Completed**:
A task marked finished; its progress is 100%, unless it is Won't Do.

**Won't Do**:
A Completed Task that was set aside rather than finished; it keeps the progress it had and can be reopened like any Completed Task.
_Avoid_: Cancelled, Abandoned, a fourth status.

**Removed**:
A reversible, non-destructive disposition of a task, note, list or Note Folder, separate from a task's work status. Removing a list or folder hides what is inside it without changing their own disposition; Removed items are never purged automatically.
_Avoid_: Deleted, Permanently Deleted.

**Priority**:
One of five urgency/importance levels: Very Low, Low, Medium, High, Very High.

**Difficulty**:
An optional estimate of how hard a Task is: Very Easy, Easy, Medium, Hard or Very Hard; a Task without one has No Difficulty.
_Avoid_: Effort, complexity.

**Tag**:
A short label on a Task (up to 16 per Task, 40 characters each) used to filter. Tags that differ only in capitalisation are one Tag shown with one spelling everywhere. Correcting that spelling on a Task that carries the Tag corrects it on every Task; adding the Tag in another capitalisation to a Task without it keeps the spelling the others show (owner, batch 5, 2026-12-09).
_Avoid_: Label, category.

**Custom Order**:
The order a person gives the Tasks of one List by dragging them within a work-status group; each List keeps its own, and it never moves a Task to another group.
_Avoid_: Manual sort, position.

**Progress**:
A task's 0–100% completion indicator, accompanied by progress notes and a next step.

**Note**:
A standalone editable document that can optionally be linked to a task.

**Exclude from AI**:
A note-level privacy control that prevents access to that note via AI-facing interfaces.

**Progress Entry**:
An immutable dated record of a Task's progress update or work-status transition.

**Pomodoro Session**:
One timed stretch of focus, optionally for one Task, followed by a break the person starts. A session that reaches its end is Finished and counts as a session and toward focus time; one the person ends with Start break before its end is Ended Early and counts only its minutes toward focus time; a stopped one is kept as Stopped and counts nothing.

**Ended Early**:
A Pomodoro Session whose focus the person ended with Start break before its planned end, because they stopped to rest rather than quit. Its minutes of focus count toward focus time and its Task's Progress Entry, but it is not counted as a session and does not move the cycle toward the long break.
_Avoid_: Partial, short session.

**Pause**:
A hold on a running Pomodoro focus or break: its time stops until Resume, and paused time never counts as focus, break or Overtime.

**Overtime**:
Focus time after a Pomodoro Session's planned end that the person chooses to count because they kept focusing; it is added to that session.
_Avoid_: Extension, snooze.

**Next Step**:
The next intended action recorded against a Task to help a person or AI resume work.

**Note Link**:
A reversible association between a Task and a Note; removing the association does not remove either entity.

**Note Folder**:
A category that organizes Notes independently from Task Lists. A Note Folder can contain other Note Folders, at most five levels deep, so they form a tree; sibling names are unique ignoring case.
_Avoid_: Folder alone where a Task List could be meant.

**Pinned**:
A Note kept above the other Notes in every Note list it appears in. Pinning, like moving a Note to another Note Folder, changes where it is shown, not what it says.

**Manual Order**:
The order a person gives Lists, and a folder's subfolders, by moving them. It is not a sort; a new one lands at the bottom.
_Avoid_: Sort order, Rank.

**Style**:
The optional icon and colour of a List or Note Folder: one Lucide icon from Tasknotes' curated set and one of twelve named colours. Without either, it keeps the default look (folder icon in the accent). Emoji in a name are part of the name, never a Style.
_Avoid_: Appearance (that is the light or dark theme), Theme, Label colour.

**Audit Entry**:
An immutable dated record that an official Tasknotes interface made or attempted a consequential change.

**Bulk Change**:
One request that removes, restores, moves or sets the status of several Tasks, or removes or restores several Notes; through an AI interface, also removing a List or Note Folder that holds anything. An AI interface can only ask for it: the request waits, with its preview, until the person approves or declines it in the desktop app, and the AI reads its status (pending, applied, declined, stale, expired). It applies all or nothing, and only while nothing it named (nor a move's target List) has changed; a request expires after a day.
_Avoid_: Batch, mass edit.

**Backup**:
A consistent local copy of all Tasknotes data, taken automatically once a local calendar day while Tasknotes runs (Daily), on request (Manual), and just before a restore (Pre-restore). Daily backups follow the 7 daily / 4 weekly / 3 monthly retention, the 10 newest Manual backups are kept, and Pre-restore backups are never removed automatically. Retention prunes backup copies only, never live Tasks, Notes or Lists.

**Backup Manifest**:
The record beside each Backup of when and why it was taken, its schema version, size and checksum; a restore refuses a Backup that does not match its manifest.

**Restore**:
Replacing all current data with a validated Backup, after stopping every other writer and keeping a Backup of the current data. The Audit Entries made since the Backup are kept, and the restore itself is recorded as one. A Note marked Exclude from AI now stays so, a Bulk Change in the Backup that the person decided since stays decided, and whatever changed since gets a new revision, so a client holding an old one is refused. Windows and commands that opened the data before must reload before they can change anything.
_Avoid_: Restore alone where restoring an item from Removed is meant.

**Export**:
A copy of Tasks and Notes written as JSON or Markdown for the person to keep or move elsewhere. An export made through an AI interface never contains Notes marked Exclude from AI.

## Online (batch 6)

Designed with the owner on 2026-12-09 (ADR 0015–0020, `.scratch/tasknotes-batch-6/`) and **not built yet**. Until its tickets land, the entries above describe the code as it is; where an entry here changes one above, it says so.

**Account**:
One person's place in Tasknotes online, signed in with their Google account; it holds that person's own database of Tasks, Lists, Notes, Pomodoro Sessions and history, which no other Account reads except through a Shared List (ADR 0015, ADR 0017). Tasknotes always works inside an Account; there is no local-only mode.
_Avoid_: User (in prose for people), Workspace, Profile, Tenant.

**Operator**:
The person who runs Tasknotes online (the owner). The Operator sets the Sign-up Limit and quotas and sees each Account's email, sign-up date and usage, never its content (ADR 0017).
_Avoid_: Admin (the page is Admin; the person is the Operator), Superuser.

**Sign-up Limit**:
The most Accounts Tasknotes online accepts, 10 at first; the Operator can raise or remove it. A Google sign-in beyond it creates no Account and joins the Waitlist.

**Waitlist**:
The emails of people who signed in with Google while the Sign-up Limit was reached, kept for the Operator in order.

**Account Deletion**:
Permanently erasing one Account and all its data, done by the Operator only when the Account's owner asks. It is the one permanent deletion in Tasknotes; inside an Account nothing is ever purged (ADR 0002, ADR 0017).
_Avoid_: Removed (Removed is reversible), Delete alone.

**Device Copy**:
The copy of an Account's data (and the Shared Lists it belongs to) that each signed-in Mac, Windows PC or browser keeps so screens answer at once (ADR 0016). It is never the record: the Account's database online is. The local database used before Accounts is never reused as a Device Copy.
_Avoid_: Cache (in UI text), Replica, Offline copy, Local database.

**Pending Change**:
A change already shown from the Device Copy that the Account's database online has not yet confirmed. Confirmed, it stays, decided field by field against edits made elsewhere meanwhile (ADR 0021); refused (a permission or a limit), it is taken back and the person is told. It stays on the device across a restart and a sign-out until it is sent.
_Avoid_: Unsaved (that is an edit not yet submitted), Queued, Draft.

**Overwritten Version**:
The value a field held from one writer (a device, an Agent Key or a Member) that a later edit of the same field replaced, when the two edits did not see each other: the edit made last by the clock wins, and the other is kept here. Kept until the person dismisses it, which hides it and can be undone; bringing one back is a new edit made now.
_Avoid_: Conflict (that is a refused change), Lost edit, Losing version.

**Offline**:
A device that has lost its connection for longer than a short grace (about 30 seconds). It keeps showing its Device Copy and takes every edit as a Pending Change, under the banner "Offline — your changes are sent when you're back" with how many wait; only approving or declining a Bulk Change waits for it to be back (ADR 0021). It sends its Pending Changes once it is back. A browser tab whose copy is only in memory (a private window) takes no edit while Offline, and its banner says so.

**Agent Key**:
A secret an Account creates in Settings for one AI agent or the CLI, shown once, named, revocable, with its last use shown. Every AI request names one; it replaces the local grant of the CLI and MCP (ADR 0018).
_Avoid_: API key, Token (in UI text), Password.

**Shared List**:
A List its Owner has shared with Members. It and its Tasks stay in the Owner's Account; Members see and work on them from theirs (ADR 0019). Its Sub-Lists are not shared, its Tasks cannot be Also In another List, and Notes linked to its Tasks stay visible only to their own Account.
_Avoid_: Team, Project, Shared folder, Workspace.

**Owner**:
The Account a Shared List belongs to. Only the Owner renames, styles, moves or removes it and decides who its Members are.
_Avoid_: Admin, Creator.

**Member**:
An Account a Shared List is shared with. A Member adds, edits, completes, reopens, assigns and reorders its Tasks, moves them to Removed and restores them, writes their Progress and edits their Subtasks, and may leave the Shared List.
_Avoid_: Collaborator, Guest, Participant.

**Assignee**:
The one Account, the Owner or a Member, responsible for a Task in a Shared List; a Task has at most one. Removing a Member leaves their Tasks with no Assignee.
_Avoid_: Owner (that is the Shared List's), Responsible, Delegate.

**Assigned to me**:
The view of every active Task, in any List the Account can see, whose Assignee is that Account; it carries a count of the unfinished ones.

**Snapshot**:
A Backup taken online: a consistent copy of one Account's database and the list of its images, kept in R2 under the Backup retention (ADR 0020). Once the Account is in use, Backup and Restore mean Snapshots.

### How batch 6 changes the entries above

- **Task**: its images live in R2, not in the database (ADR 0020); a Task in a Shared List may have an Assignee.
- **Exclude from AI**: unchanged in meaning; enforced by the Account's database online for every AI request, the remote MCP included (ADR 0018).
- **Audit Entry**: also records which Account acted and through which Agent Key, beside the interface, which can now be the website.
- **Bulk Change**: the person approves it in any signed-in window of the Account, the website included.
- **Backup** and **Restore**: see Snapshot; a Restore replaces one Account's data and never touches another Account's, and every Device Copy of the restored database rebuilds itself from the Account.
- **Removed**: unchanged; Account Deletion is the only permanent deletion.
