# Tasknotes — Specification, batch 6: online Accounts, website, Windows, Shared Lists

**Status:** designed with the owner on 2026-12-09 (`/grill-with-docs`, three rounds) and approved by the owner the same day ("Ya, setuju" on Draft PR #70); ready for implementation, Ticket 01 first.
**Source:** four Tasks in the owner's feature List: an online database per account, a website version, a Windows version, and assigning Tasks to people. Each carried little more than its title; every decision below came from the grilling.
**Decisions:** ADR 0015–0020; glossary section "Online (batch 6)".
**Issue tracker:** `.scratch/tasknotes-batch-6/issues/`. Book: `progress/tasknotes-batch-6.md`.
**Delivery:** one Draft PR per ticket with an AI review gate, as in batches 4 and 5. Each of the following needs the owner's "ya" on its own:
- merging to `main`;
- every deploy to `tasknotes.adamaja.store`;
- every public release of the apps;
- anything paid;
- creating the Google OAuth client;
- the dry run of the move on a copy of the owner's real data, and the move itself;
- access to the owner's Cloudflare account (Wrangler sign-in), first needed by Ticket 01's go/no-go.

## Problem Statement

Tasknotes lives in one SQLite file on the owner's Mac. The owner cannot reach their Tasks from a browser, a phone or a Windows PC, and cannot hand a Task to someone else. Other people cannot use Tasknotes at all.

## Solution

Tasknotes becomes an app people sign in to with Google. Each Account's data is its own SQLite database in a Cloudflare Durable Object, run by the same Rust core as today. The Mac app, a new Windows app and a website (comfortable on a phone) all show the same Account, and all answer instantly from a Device Copy while the Account online confirms each change. A List can be shared with other Accounts, and a Task in it can be given to one of them. AI agents reach an Account with Agent Keys, locally or through a remote MCP, so Claude on a phone can use Tasknotes too.

## Owner decisions (2026-12-09)

**Round 1**
- **Q1 — who:** sign-in with Google only, and every Account uses its own database. Usable by anyone, easily, before any official launch.
- **Q2 — where the data lives:** online-first; the server is the record. Condition: it must stay responsive and never look laggy.
- **Q3 — phone:** the website must be comfortable on a phone.
- **Q4 — Windows:** a Windows app from the same code, built after the website.

**Round 2**
- **Q5 — host:** fully Cloudflare (Workers, Durable Objects, R2), chosen over a VPS or the home server. The cost is porting the core's storage; see Risks.
- **Q6 — existing data:** the app always uses an Account. The owner's local data moves once into their Account after a Backup, and the local mode goes away.
- **Q7 — assigning:** Shared Lists, as in TickTick, with an "Assigned to me" view.
- **Q8 — address:** `tasknotes.adamaja.store`.
- **Q9 — sign-up:** anyone may sign up with their own Google account, at most 10 Accounts for now. The owner wants to lift that limit later.
- **Q10 — AI:** Agent Keys created in Settings, and MCP served at `/mcp`. This approves network exposure of an AI interface.
- **Q11 — order:** Database Online and Accounts → website and phone → Shared Lists and Assign → Windows.

**Round 3**
- **Q12 — Members:** Members work on every Task of a Shared List; only the Owner renames, removes or manages Members.
- **Q13 — other people's data:** a privacy page; the Operator never opens Accounts, and Admin shows email, dates and usage only. An Account is permanently deleted on its owner's request to the Operator, the only permanent deletion.
- **Q14 — Assignee:** one Assignee per Task, a badge on "Assigned to me", desktop notifications, no email yet.
- **Q15 — Notes:** Notes linked to a shared Task stay private to their Account.
- **Q16 — downloads:** a public download page for the Mac and Windows apps now, without paid code signing. Signing comes with the official launch.

**Summary:** approved as written ("Sesuai, tulis"), including the details the agent decided, listed under "Design decisions".

## User Stories

**Accounts and sign-in**
1. As a new person, I open `tasknotes.adamaja.store`, choose "Continue with Google", and land in my own empty Tasknotes with an Inbox, ready to add a Task.
2. As the 11th person to sign up while the Sign-up Limit is 10, I see "Tasknotes is limited to 10 people for now" and my email joins the Waitlist; no Account is made.
3. As the Operator, I open Admin and see each Account's email, sign-up date, last activity and storage, the Waitlist, and the Sign-up Limit, which I can raise or turn off. I never see anyone's Tasks or Notes.
4. As the Operator, when someone asks to delete their Account, I find it in Admin. I see exactly what will be erased, including Shared Lists whose Members would lose them, and confirm it.
5. As anyone, I can read a short privacy page before signing in.

**The owner's Mac**
6. As the owner, the first time the new Mac app starts, it asks me to sign in. It takes a Backup of my local data, then moves my Tasks, Lists, Notes, images, Pomodoro history and audit history into my Account once and shows me the counts, which match what I had.
7. As the owner, every click, check, drag and list page responds as fast as it does today, even though the record is online.
8. As the owner, a change I make on my phone shows up on my Mac within about a second, without reloading.
9. As the owner, when my internet drops briefly, nothing visible happens. When it stays down, a quiet "Offline, read only" banner appears, I can still read everything, and the changes I made before it dropped are sent when it returns.
10. As the owner, if a change of mine is refused online (someone else changed the Task first), the screen shows the Task as it really is and tells me plainly.
11. As the owner, Pomodoro, ambient sound, the menu-bar item and Quick Capture work as today, and finished Pomodoro Sessions are kept in my Account. Even Offline, a Quick Capture Task and a finished Pomodoro Session are kept and sent later.

**Website and phone**
12. As a signed-in person, the website shows the same Tasks, Lists, Notes, Removed and Settings as the Mac app, with the same keyboard shortcuts, in light and dark.
13. As a person on a phone, I can open Lists from a drawer, add a Task with one field, check Tasks off, open a Task to edit its notes (including adding a photo from the camera roll), Subtasks and Progress, and read my Notes, all without zooming or sideways scrolling.
14. As a person on the website, I approve or decline an AI agent's Bulk Change there, as I would in the Mac app.

**AI**
15. As the owner, I create an Agent Key named "Claude Code" in Settings, see it once, and paste it into my agent's configuration. I can see when each key was last used and revoke it.
16. As the owner, Claude on my phone can connect to `https://tasknotes.adamaja.store/mcp` with an Agent Key and use the same tools as the local MCP.
17. As the owner, my local `tasknotes` CLI and `tasknotes-mcp` keep working after the move, now with an Agent Key, and still never show Notes marked Exclude from AI.
18. As the owner, the history of a Task tells me which agent (by Agent Key name) changed it.

**Shared Lists and Assign**
19. As an Owner, I share my List "Website launch" with a person by email. If they already have an Account, it appears under "Shared with me" in their sidebar at once; if not, it appears when they sign up.
20. As a Member, I add, edit, complete, reorder and remove Tasks in the Shared List and write their Progress. I cannot rename, style, move or remove the List or change its Members, and I can leave it.
21. As anyone in a Shared List, I set a Task's Assignee to myself, the Owner or another Member, or to nobody.
22. As an Assignee, the Task appears in "Assigned to me" with a badge counting unfinished Tasks, and my desktop app notifies me when someone else assigns me.
23. As a Member, I see the Task's own notes, images, Subtasks and Progress, but not the Notes the Owner linked to it.
24. As anyone in a Shared List, the history says who did what ("Rina · Completed"), using the display name each person sets in Settings.
25. As an Owner, removing a Member leaves their Tasks unassigned, and removing the Shared List hides it from every Member until I restore it.

**Windows and downloads**
26. As a Windows user, I download Tasknotes from the download page, get past the SmartScreen warning with the steps shown there, sign in with Google, and use the same app as on the Mac: tray icon, Quick Capture shortcut and Pomodoro notifications included.
27. As a Mac user other than the owner, I download the Mac app from the same page and open it with the "Open Anyway" steps shown there.
28. As any desktop user, the app tells me when an update is ready and installs it when I agree.
29. As a person anywhere, Pomodoro "today" and the daily Snapshot follow my Account's time zone, and overdue marks follow my device's, on Windows too.

## Design decisions

### Architecture (ADR 0015, ADR 0016)

**Account databases.** Each Account is one Durable Object with SQLite storage, named by the Account id, running `tasknotes-core` compiled to `wasm32-unknown-unknown` inside a Worker.
- The core gains a storage seam, a small `Db` interface (prepare/execute/query rows/transaction), with two backends: rusqlite (native and browser) and `SqlStorage` (Durable Object).
- Migrations record their version in a `schema_meta` table instead of `PRAGMA user_version`.
- WAL, `busy_timeout` and `query_only` exist only in the rusqlite backend.

**The Worker** is a thin router:
- sign-in, sessions and Agent Keys;
- the directory of Accounts, memberships, the Sign-up Limit and the Waitlist, kept in a separate Directory Durable Object;
- R2 image upload and download;
- `/mcp`;
- static website assets.

It never holds a business rule.

**Commands and the change feed.** Every write is a command envelope `{command, args, read_revision, client_change_id}`. The Durable Object runs it through the core in one transaction, then appends the changed rows to a change feed with a sequence number. Clients connect a hibernating WebSocket per database they see (their Account, plus each Shared List's Owner) and resume from their last sequence number. The feed is kept 30 days; a client further behind, and every client after a Restore, gets a `resync` event and rebuilds its Device Copy in pages, dropping and reporting its Pending Changes. CLI and MCP still answer `database_restored`.

**Device Copy.**
- **Desktop:** a new SQLite file per Account in the app data folder, read and written by the native core. The pre-Account local database is never reused or erased; sign-out removes only the Device Copy.
- **Website:** the core in wasm with SQLite in the Origin Private File System (rusqlite ≥ 0.38 with `sqlite-wasm-rs`).
- **Fallback:** if the browser path proves unworkable in Ticket 04, the website keeps an in-memory copy loaded from the Account, still answering from memory.
- Local commands run first on the copy as Pending Changes. Feed rows are applied as data (no rules re-run), then pending commands are replayed on top. A refused command is rolled back and reported.

**Offline:** a grace of about 30 seconds, then read only with a banner, except Quick Capture Tasks and finished Pomodoro Sessions, which only add and are still taken. Pending Changes are sent on reconnect.

**Performance budget:**
- a list page from the Device Copy in under 50 ms;
- visible feedback in under 100 ms;
- scrolling near 60 FPS;
- a remote change visible in under 1 s (p95).

Measured as in batch 2, on an awake screen with a real wheel for FPS.

**Time zone:** each Account stores an IANA time zone from its signing-in device, and the core computes calendar days (daily Snapshot, Pomodoro "today") from it on every host. Overdue marks stay computed by each window in the device's zone, as today (`src/lib/deadlines.ts`).

### Accounts and the Operator (ADR 0017)

**Sign-in:**
- Google OIDC only, with `openid email profile`.
- Website sessions use a 30-day rolling HTTP-only cookie.
- Desktop sign-in opens the system browser at the Worker's sign-in page; after Google, the Worker hands a one-time code to the app's loopback address, which the app exchanges for a device session kept in the OS keychain (macOS Keychain, Windows Credential Manager). One Google client (Web application) serves every client.
- Each Account has a display name, from Google at first, editable in Settings.

**Sign-up:**
- A Sign-up Limit of 10 and a Waitlist, both editable in Admin. Until the website ships (Ticket 04) the limit is 1, so only the Operator can sign up; the Operator raises it then.
- The consent screen is published "In production", with home page and privacy policy links.

**Admin** at `/admin`, for the Operator only, shows:
- each Account's email, sign-up date, last activity and storage;
- the Waitlist;
- the Sign-up Limit, which the Operator can set;
- per-Account quota (1 GB default);
- the Account Deletion flow.

**Limits:** rate limits on sign-in, writes and AI requests.

**Privacy page** at `/privacy`, plain language: what is stored, where (Cloudflare), who can technically reach it, that the Operator does not open Accounts, and how to ask for deletion.

### AI (ADR 0018)

**Agent Keys:**
- Shown once, then stored only as a SHA-256 hash.
- Prefixed so they are recognisable in leaks (`tnk_`).
- Revocable, with their last use shown.

**The MCP tools** today's `tasknotes-mcp` offers are served at `/mcp` (streamable HTTP, stateless) with the same names, schemas and envelopes. `tasknotes-mcp` (stdio) and `tasknotes` (CLI) become thin clients reading `TASKNOTES_AGENT_KEY` or the keychain. `ai_access` and `tasknotes access grant` are retired with a message pointing to Agent Keys.

**Rules carried over:**
- Exclude from AI and Bulk Change approval are unchanged in meaning.
- Approval works from any signed-in window.
- Audit Entries record the Account, the interface (`desktop`, `web`, `cli`, `mcp`) and the Agent Key name.

### Shared Lists and Assign (ADR 0019)

- **Sharing and storage:**
  - Sharing is by email; a pending share waits for that person's sign-up.
  - A membership table lives in the Owner's database, and the Directory maps each Member to their Shared Lists.
  - Members see "Shared with me" in the sidebar, below their own Lists.
  - Any List can be shared, a Sub-List included, except Inbox and a List in Removed. A List whose Tasks are Also In other Lists is refused until they are taken out.
- **Roles:**
  - Members add, edit, complete, reopen, assign, reorder, remove to Removed and restore Tasks, write Progress and edit Subtasks.
  - Only the Owner renames, styles, moves or removes the List and manages Members.
  - Members may leave.
- **Assignee:**
  - Each Task has one Assignee (Owner or Member), or none.
  - "Assigned to me" is in the sidebar with an unfinished count.
  - A desktop notification fires when someone else assigns you.
  - Assignee is settable from the Task, the right-click menu and AI interfaces (`task_assign`).
- **Kept simple in this batch:**
  - Sub-Lists of a Shared List are not shared.
  - There is no Also In across a Shared List.
  - Only the Owner moves Tasks between their Lists and their Shared List; a Task moved out loses its Assignee.
  - A Member's images go to the Owner's data and quota.
  - A Bulk Change covers one database; a Member's agent's request on a Shared List lives in the Owner's database and that Member approves it.
  - Linked Notes stay private.
- **Who acted:**
  - Progress and history rows show the actor's name, taken from Google, editable in Settings.
  - Custom Order positions are shared, and sort choices are per person. A drag under another sort rewrites the shared order and moves the Task in the Owner's database in one transaction, then switches that person's own view to Custom (ADR 0019, amending ADR 0010).

### Images and Snapshots (ADR 0020)

- Image bytes are in R2 at `accounts/<account>/images/<id>`, and the Account database keeps image metadata. Upload goes through the Worker, which checks first bytes, 10 MB and quota.
- Snapshots per Account are written to R2:
  - Daily, under the 7/4/3 retention;
  - Manual, with the 10 newest kept;
  - Pre-restore, never pruned.
- A person restores their own Account in Settings. The 30-day point-in-time recovery stays an Operator tool.
- Export is unchanged.

### Clients

**One React app, two shells.** The UI talks to the core through one transport interface:
- desktop: Tauri commands to the native core and its Device Copy;
- web: calls into the wasm core and its Device Copy in a Web Worker.

Nothing in `src/` calls Tauri directly outside the transport and the desktop-only features.

**Desktop-only:** Pomodoro timer and notifications, ambient sound, tray or menu bar, global Quick Capture shortcut, window placement. The website hides them and shows Pomodoro history read only.

**Phone layout** (the website below 768 px):
- the sidebar becomes a drawer;
- the Task row keeps check, title, priority symbol and Progress;
- an open Task becomes a full-screen sheet;
- tap targets are at least 44 px;
- photos can be taken from the camera or library;
- installable as a home-screen web app (manifest and icons, no offline service-worker promises beyond the Device Copy).

**Windows:**
- tray icon in the notification area;
- `Ctrl` shortcuts (the `platform.rs` words already exist);
- Pomodoro notifications through Windows toast notifications;
- data folder under `%APPDATA%`;
- NSIS installer.

**Distribution (Q16):**
- GitHub Actions builds the Mac (universal) and Windows apps on a version tag and publishes them to GitHub Releases of the public repository. The Mac bundle is re-signed ad hoc (`codesign --force --deep -s -`) before packaging, because the `tauri build` bundle's ad-hoc seal is broken (seen on 2026-12-09).
- `tasknotes.adamaja.store/download` links the latest release and shows the "Open Anyway" (macOS) and "More info → Run anyway" (SmartScreen) steps.
- The Tauri updater, which uses its own free signing key, offers updates in the app.
- Apple notarization and Windows code signing wait for the official launch (paid; the owner's "ya").

## Out of scope

- Official public launch, billing, self-service Account Deletion, other sign-in providers, email of any kind, iOS and Android apps.
- Full offline editing (ADR 0016 keeps the path open).
- Sharing single Tasks, sharing Sub-Lists, Also In across Accounts, several Assignees, per-key AI permissions.
- Pomodoro on the website, and Notes sharing.
- Paid code signing and notarization.

## Test seams

- **Core (Rust, both backends):** the existing test suite runs against rusqlite and, through a test harness, against the Durable Object backend in `wrangler dev` / Miniflare. Added tests cover:
  - the command envelope;
  - the change feed and replay;
  - Shared List roles;
  - time zones;
  - the query limits (100 parameters, 5 compound SELECTs, 50-byte LIKE patterns).
- **Worker (Vitest with `@cloudflare/vitest-pool-workers`):** sign-in callback, Sign-up Limit and Waitlist, sessions, Agent Keys, `/mcp` envelopes, rate limits, R2 upload checks, Admin access.
- **Clients (Vitest + Testing Library):** the transport seam, Pending Change and rollback, the Offline banner, phone layout at 375 px, "Shared with me", "Assigned to me".
- **End to end:** two Accounts in a local `wrangler dev` with synthetic data. A change on one client appears on the other within a second, and a revoked Agent Key is refused.
- **Native checks:** the Mac app against a preview deployment; the Windows build on a Windows machine or VM; the phone layout in a real phone browser.
- **Synthetic fixtures only.** No screenshot or log with real data in the repository.

## Tickets, in working order

1. **Core on Cloudflare** — `issues/01-core-on-cloudflare.md`. Opens with the go/no-go check.
2. **Accounts, sign-in, Admin and Agent Keys** — `issues/02-accounts-and-agent-keys.md`. Blocked by 01.
3. **The Mac app works in an Account** — `issues/03-mac-app-in-an-account.md`. Blocked by 01 and 02.
4. **Website and phone** — `issues/04-website-and-phone.md`. Blocked by 03.
5. **Shared Lists and Assign** — `issues/05-shared-lists-and-assign.md`. Blocked by 04.
6. **Windows app, download page and releases** — `issues/06-windows-and-downloads.md`. Blocked by 04; can run beside 05.

The four Tasks map to the tickets as follows:
- Database Online = 01–03
- website = 04
- Assign Task = 05
- Windows = 06

## Risks

- **The Durable Object port (largest).** Rust has no `transactionSync` binding, the FTS5 tokenizer is untested there, there are 207 SQL call sites, and the query limits apply. Ticket 01's first step is a go/no-go check in a real Durable Object. A failure stops work and goes back to the owner; the documented fallback is the VPS host, which keeps everything else in this spec.
- **The browser Device Copy.** SQLite on OPFS through `sqlite-wasm-rs` is newer than the native path. Ticket 04 has a fallback.
- **Unsigned apps.** macOS and Windows warn on first open. The download page explains the steps, and signing arrives with the official launch.
- **Cost.** The Free plan's 5 GB of Durable Object storage in total is less than ten 1 GB quotas, and feed and search-index writes count toward its daily row writes. Expect Workers Paid (US$5 a month) once real use grows (the owner's "ya").

## Owner steps (production or paid, each with its own "ya")

- Sign Wrangler in to the owner's Cloudflare account for Ticket 01's go/no-go (a throwaway Durable Object, synthetic data).
- Create the Google OAuth client and publish the consent screen (Ticket 02).
- Raise the Sign-up Limit from 1 to 10 when the website ships (Ticket 04).
- Approve the first deploy to `tasknotes.adamaja.store` and each one after.
- Approve the dry run on a copy of the real data (local `wrangler dev` only, nothing uploaded), then the real move into the owner's Account after a verified Backup (Ticket 03).
- Approve the first public release on the download page (Ticket 06).
- Approve Workers Paid if the Free plan's limits are reached.
