# 02: Accounts, sign-in, Admin and Agent Keys

**What to build:** Google sign-in that creates an Account (its own Durable Object), with the Sign-up Limit, the Waitlist, Admin, the privacy page, Account Deletion on request, quotas and rate limits. Agent Keys, the remote MCP at `/mcp`, and the CLI and stdio MCP become thin clients (spec: Accounts and the Operator, AI; ADR 0017, ADR 0018).

**Blocked by:** 01

**Status:** ready-for-agent. The owner creates the Google OAuth client and approves the first deploy (see Owner steps).

**Implementation:** in progress on `feat/batch6-02-accounts`. Steps A (Google sign-in, the Directory, the Sign-up Limit and Waitlist, web sessions), B (the desktop sign-in through a loopback code), C (Agent Keys, the key's name in the audit), D (the remote MCP at `/mcp`), E (Admin, Account Deletion, `/privacy`, quotas, rate limits) and F (the CLI and stdio MCP as thin clients) are done; see Comments. Retiring the local mode and `access grant` moved to Ticket 03 (owner, 2026-12-11).

## Acceptance criteria

- [ ] **Sign-in.**
  - "Continue with Google" (OIDC, `openid email profile`, PKCE, state and nonce checked) creates an Account on first sign-in, or opens it.
  - Desktop sign-in endpoint: the app opens the Worker's sign-in page with its loopback port; after Google, the Worker sends a one-time code (single use, 60 s) to `http://127.0.0.1:<port>/`, and the app exchanges it for a device session. No Desktop-app Google client.
  - Each Account has a display name (from Google, changeable through the API; the Settings field arrives in Ticket 03).
  - The website session is an HTTP-only, Secure, SameSite cookie, rolling 30 days.
  - Sign-out ends it.
- [ ] **Sign-up Limit.**
  - With 10 Accounts, the 11th Google sign-in creates nothing, shows "Tasknotes is limited to 10 people for now", and adds the email to the Waitlist once.
  - Raising or removing the limit lets the next sign-in through.
  - The first deploy starts with the limit at 1, so only the Operator can sign up before any client exists.
- [ ] **Directory.** The Directory Durable Object keeps Accounts (Google subject id, email, display name, time zone, created, last active, quota), the Sign-up Limit, the Waitlist and Agent Key hashes.
- [ ] **Admin** at `/admin`, for the Operator's Google account only (configured by secret, never in the repo):
  - Accounts with email, sign-up date, last activity and storage; the Waitlist; the Sign-up Limit; per-Account quota.
  - No content of any Account. A test asserts that Admin responses never carry a Task, List or Note field.
- [ ] **Account Deletion.**
  - The Operator-only flow shows what will be erased, including Shared Lists owned and their Members, once Ticket 05 exists.
  - It requires typing the Account's email.
  - It erases the Durable Object, R2 prefix and Snapshots.
  - It is recorded in an Operator log that keeps no content.
- [ ] **Privacy page** at `/privacy`, plain language as the spec lists. It is linked from sign-in and from the Google consent screen.
- [ ] **Quota** (1 GB default) refuses writes that would pass it with a plain message. **Rate limits** on sign-in, writes and AI requests answer 429, which every client shows as a refusal.
- [ ] **Agent Keys** (API here; the Settings screens arrive with the Mac app in Ticket 03 and the website in Ticket 04; until then the Operator creates their own first key with a one-off Admin action).
  - Creating a named key shows it once (`tnk_…`) and stores it hashed.
  - Keys are listed with their last use, and revoked.
  - A revoked key is refused at once.
  - Keys never appear in logs, exports or URLs.
- [ ] **Remote MCP.** `/mcp` (streamable HTTP, stateless) serves every tool of today's `tasknotes-mcp` with identical names, schemas and envelopes. It accepts only an Agent Key. Exclude from AI is enforced, as in `privacy.rs` tests ported to the Worker suite.
- [ ] **Thin clients.**
  - `tasknotes` (CLI) and `tasknotes-mcp` (stdio) talk to the Account with `TASKNOTES_AGENT_KEY` or a keychain entry, keeping their commands and output.
  - `tasknotes access grant` explains Agent Keys instead.
  - The existing CLI and MCP suites pass against `wrangler dev`.
- [ ] **Audit.** Audit Entries record the Account, interface and Agent Key name, and `task_history` shows them.

## Owner steps

- Create the OAuth client in Google Cloud (Web application; redirect URIs for `tasknotes.adamaja.store` and the preview host only, matched exactly). Publish the consent screen "In production" with the home page and `/privacy`. Put the client id and secret in Cloudflare secrets: the agent prepares the exact steps, and the owner does it.
- Approve the first deploy to `tasknotes.adamaja.store` (DNS record on the existing zone).
- At deploy, set the Operator's Google email as the secret `OPERATOR_EMAIL` (who may open Admin) and a deletion contact as the variable `OPERATOR_CONTACT` (shown on `/privacy`). The agent prepares the commands, and the owner runs them; neither value goes into the repository.

## Comments

### 2026-12-11 · Plan and step A: Google sign-in, the Directory, web sessions

The ticket is done in steps, each committed and reported to the owner:
- **A:** sign-in, the Directory, the Sign-up Limit and Waitlist, web sessions.
- **B:** the desktop sign-in through a loopback code.
- **C:** Agent Keys, which replace the dev token, and the Agent Key name in the audit.
- **D:** the remote MCP.
- **E:** Admin, Account Deletion, the privacy page, quotas and rate limits.
- **F:** the CLI and MCP as thin clients.

Step A:
- **The Directory** is `tasknotes_core::directory`, a module of the core like `snapshot`, so its rules are tested natively and inside a Durable Object alike (`tests/directory.rs`, 7 tests).
  - The Worker's `Directory` Durable Object (one object, `directory`) only passes calls to it.
  - It keeps Accounts (Google subject id, email, display name, time zone, created, last active, quota 1 GB), the Sign-up Limit (1 on a new Directory), the Waitlist (each address once), sign-ins in progress (10 minutes, used once) and sessions.
- **Sessions** are `tns_` and 64 random hex digits. Only their SHA-256 is kept.
  - A session used within 30 days keeps going for 30 more. Its expiry and the Account's last activity are written at most once an hour.
  - Sign-out ends that session only.
- **Sign-in** is `GET /signin` and then `GET /auth/callback`.
  - **Request:** `openid email profile`, PKCE S256, a nonce, and a state bound to the browser by a 10-minute HTTP-only cookie.
  - **Exchange:** the code is exchanged at Google's token endpoint with the client secret and the verifier. That endpoint must be HTTPS, or the loopback address in tests.
  - **ID token:** it is read only from that exchange, with the issuer, audience (and `azp` for a list), expiry and nonce checked, and a verified email required. It comes straight from Google over TLS, so it is not checked against Google's keys, as OpenID Connect Core 3.1.3.7 allows.
- **The website session** is the cookie `tn_session`: HttpOnly, Secure, SameSite=Lax, Path=/, Max-Age 30 days.
  - It is the interface `web`, whatever the client sends.
  - It opens its own Account's database only; another id answers 404.
  - With it, a change (and the feed socket) must carry the website's own `Origin`, otherwise 403 `cross_site`.
- **Past the Sign-up Limit:** the page says "Tasknotes is limited to N people for now" ("1 person" at 1), and no session is made.
- **Not yet:** the dev token stays for the CLI and MCP tests until step C. A Worker without `TASKNOTES_DEV_TOKEN` takes none.
- **Evidence:** `test/signin.test.mjs` (6 tests) against a fake Google on the loopback address that checks the client, the redirect address and PKCE as Google does. Two deliberate breaks each turned the tests red: dropping the nonce check, and letting the client's interface header through.

### 2026-12-11 · Steps B and C: the desktop sign-in, Agent Keys

Step B, the desktop sign-in (ADR 0017):
- **Start:** the app opens `/signin?port=<p>&challenge=<SHA-256 hex of a secret it keeps>`. A port below 1024 or a missing challenge starts nothing (400).
- **After Google:** the browser goes to `http://127.0.0.1:<p>/?code=tnc_…`. The code is good for a minute, once, and no cookie is left in the browser.
- **Exchange:** `POST /v1/device/session {code, verifier}` gives a device session (`tns_…`, rolling 30 days), the interface `desktop`. A program that caught the code but not the secret gets 400, and the code stays usable for the app.
- **Not yet:** the Mac app's side (its loopback listener) arrives with Ticket 03.

Step C, Agent Keys (ADR 0018):
- **Keys** are `tnk_` and 64 random hex digits, shown once in the answer that creates them; the Directory keeps only their SHA-256.
  - A name is 1 to 60 characters, unique among the Account's working keys; a revoked key's name can be used again.
  - Listed with their creation and last use (written at most once an hour).
  - A revoked key is refused at the next request.
- **Routes:** `GET` / `POST /v1/keys` and `DELETE /v1/keys/<id>`, for the Account's own sessions only. A key cannot list, make or revoke keys, or read `/v1/me` (403).
- **Acting:** a key is the interface `mcp`, or `cli` when the request asks for it. A key asking for `desktop` or `web` is refused (400), and the core refuses a key on the person's own interfaces as well. AI rules hold: no rows, feed, images or Snapshots.
- **Audit:** schema v34 adds `agent_key` to Audit Entries; the Worker passes the name to the database's Durable Object in a header it sets itself (base64url), dropping any the client sent. A restore keeps it on carried-over entries. `audit_list` for a Task shows the Account, interface and key; `task_history` lists Progress Entries, which name nobody, so it is left as it is.
- **The dev token** now exists only in builds with `--features dev-token` (the API tests and the bench). A normal build answers 401 to it.
- **Evidence:** `tests/directory.rs` (10 tests, native and in a Durable Object), `tests/audit_web.rs` and `tests/schema_meta.rs` (the key in the audit, through a restore and a v33 upgrade), `test/signin.test.mjs` (9 tests). Deliberate breaks: dropping the restore's `agent_key` column turned the audit test red; not passing the key's name from the Worker turned the Worker test red; letting a key claim `desktop` in the Worker was still refused by the core.

### 2026-12-11 · Step D: the remote MCP at `/mcp`

- **One table of tools.** `tasknotes-mcp` is now a library and a binary. The tools and `remote` (the protocol) are the library and also build for wasm. The stdio server stays native. `tasknotes-cli` leaves its access file, Backups and exports out of a wasm build.
- **The protocol** is `tasknotes_mcp::remote::answer`, a pure function: headers and a body in, a status and a body out. It is stateless Streamable HTTP with one JSON answer and no session or stream, following `rmcp` 3.5.1's own stateless server and the 2026-07-28 specification.
  - **Clients before 2026-07-28:** `initialize` names their version, or 2025-11-25 if theirs has no handshake. JSON-RPC errors come back with HTTP 200, and results carry no `resultType`.
  - **From 2026-07-28:** every request carries `_meta` with its version and client capabilities. `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` must match the body. `server/discover` is answered, `resultType` is set, and `tools/list` carries cache hints.
  - **Refusals:** a header mismatch gets 400 with -32020, an unknown version 400 with -32022, missing `_meta` fields 400 with -32602, and an unknown method 404 with -32601.
  - **Other cases:** notifications get 202. Accept, Content-Type, JSON and batches are checked first.
- **The Worker's `/mcp`:**
  - Only POST is allowed; GET and DELETE get 405.
  - Only an Agent Key opens it. Anything else gets 401 with `WWW-Authenticate: Bearer`, the person's own sessions included.
  - A browser `Origin` other than the website's gets 403.
  - The key's own Account answers. `/v1/db/<id>/mcp` is not a door (404).
- **In the Account's Durable Object:**
  - Each tool call runs through `TaskStore::run_fed` (new in the core), so an agent's change reaches the change feed as one entry, and every copy sees it.
  - The day's Snapshot is taken before a tool that may write.
  - The first call through a key after a Restore answers `database_restored`, as the local server does after one. The last epoch each key saw is kept in the Durable Object's storage.
- **Clients:** Claude Code adds it with `--header "Authorization: Bearer tnk_…"`, and claude.ai as a custom connector with the API key sent as `Authorization: Bearer` (help center, checked 2026-12-11). Not checked: whether a connector added on the web also appears in the phone app.
- **Evidence:**
  - `tasknotes-mcp/tests/remote.rs` (4 tests): every protocol rule above, and `tools/list` byte-identical to the local stdio server's.
  - `tests/commands.rs`: `run_fed` feeds one entry, and a read feeds none.
  - `test/mcp.test.mjs` (6 tests in `wrangler dev`): only an Agent Key opens it, a change is fed and audited under the key's name, the Restore refusal, and a 2026-07-28 `server/discover`.
  - The three privacy tests of `tasknotes-mcp/tests/privacy.rs`, ported: an excluded Note answers like an id never used, listings and counts leave it out, and the flag can be neither seen nor changed.
  - Deliberate breaks each turned tests red: an unchecked `Mcp-Name`, unstripped `resultType`, capture switched off in `run_fed`, a tool call outside `run_fed` (the feed did not move), and tools run with the window's rights (privacy tests failed).
- **Test files:** the fake Google and `wrangler dev` moved to `test/world.mjs`, shared by `signin.test.mjs` and `mcp.test.mjs`.
- **Suites (2026-12-11):** core 533 with conformance, CLI 71, MCP 59, e2e 8, bench 3, src-tauri 92, the Durable Object harness 349, the Worker 30 (api 15, sign-in 9, MCP 6). Clippy and fmt are clean, and the Worker's wasm is 943 KB gzip (budget 3 MB; it was 663 KB).

### 2026-12-11 · Step E: Admin, Account Deletion, the privacy page, quotas and rate limits

- **The Operator** is the website session (cookie) of the Account whose email is `OPERATOR_EMAIL`. That is a secret set at deploy and never in the repository. Anyone else, an Agent Key or a desktop session gets 404, as if Admin did not exist. With no `OPERATOR_EMAIL`, nobody has Admin.
- **Admin** at `/admin` is one page (`admin.html`, `admin.js`) over `/admin/api/`, under a strict CSP. Every value is put on the page as text. It shows:
  - each Account's email, name, sign-up date, last activity, storage against its quota, and its Snapshots;
  - the Waitlist;
  - the Sign-up Limit, which it can set or remove;
  - the per-Account quota, which it can set;
  - the Operator log;
  - the Operator's own Agent Keys, the one-off way to make the first key until Tickets 03 and 04.
- **No content in Admin.** The Directory holds none, and from an Account only sizes and counts are read (`/internal/<id>/usage`, an address only the Worker reaches). A test signs a second person up with marked Tasks and Notes, then checks every Admin answer, the page and its script: no marker and no content field (`title`, `description`, `markdown` and the like).
- **Account Deletion:**
  - **Preview:** it shows the email and name, the database size, images, Snapshots, signed-in devices, Agent Keys and Shared Lists (always none until Ticket 05).
  - **Confirm:** it needs the Account's email typed (case and outer spaces aside).
  - **Then, in order:**
    1. The Directory shuts every door: sessions, desktop codes and keys go, and sign-in answers `account_deleting`.
    2. The Account's Durable Object erases its R2 prefix (image bytes and Snapshots), closes its feed sockets, and calls `deleteAll`. It answers only once the prefix lists empty and no table is left.
    3. The Account goes from the Directory.
  - **Failure:** an erase that fails half way leaves the Account marked as being deleted, and the Operator retries.
  - **Operator log:** it keeps counts and the Account id, never the address.
  - **Afterwards:** the same Google account may sign up again, as a new, empty Account.
- **`/privacy`** says what is kept, where, who can technically reach it and that the Operator does not open Accounts. It also says how to ask for deletion: the contact is `OPERATOR_CONTACT`, set at deploy, and Cloudflare's recovery copy goes within 30 days. Every sign-in page links to it. Linking it from the Google consent screen is part of the owner's step.
- **Quota:** 1 GB by default. It counts the database (`databaseSize`) and the images' bytes, not the Snapshots (ADR 0020).
  - The Worker sends the Account's quota with each request, from the session or key lookup it already makes, so there is no extra round trip.
  - A command, image, import or writing MCP tool that would pass the quota gets 507 `quota_exceeded`: "This Account's storage is full (… of …). Nothing more can be added; ask the Operator for more space." Nothing stored is touched.
- **Rate limits:** each gets 429 `rate_limited` with `Retry-After`.
  - **The limits:** sign-ins per address (`SIGN_IN_LIMIT` per 10 minutes, default 20) and signed-in requests per address (`REQUEST_LIMIT` a minute, default 1,200), both in the Directory, which every request already passes. Writes per Account (`WRITE_LIMIT` a minute, default 600) and AI requests per Account (`AI_LIMIT` a minute, default 300), in the Account's Durable Object.
  - **How they count:** the counts are kept in memory (`tasknotes_core::limits`), so they start again when Cloudflare restarts an object. They guard against abuse; they are not a bill.
- **Evidence:**
  - Core: `tests/directory.rs` (+2 tests, 12 in all), `tests/limits.rs` (2) and `tests/task_images.rs` (+1).
  - Worker: `test/admin.test.mjs` (5) and `test/limits.test.mjs` (4).
  - Five deliberate breaks each turned tests red: Admin open to any signed-in person; no quota check; the database kept on erase; R2 kept on erase; no per-address limit.

### 2026-12-11 · Step F: the CLI and the stdio MCP as thin clients

- **Owner's decision (🔴, 2026-12-11), recorded as a change to this ticket:** "two modes until Ticket 03".
  - The spec retires `ai_access` and `tasknotes access grant` here. The owner's real data (127 Tasks) stays in the local database until Ticket 03 moves it, and a build installed in between must not cut Claude off from it.
  - So a data directory named outright (`--data-dir` or `TASKNOTES_DATA_DIR`) is still the local database, and with no Agent Key both programs work locally as before.
  - With a key and no data directory named, they use the Account. Retiring the local mode moved to Ticket 03's criteria.
- **The key and the address:** `TASKNOTES_AGENT_KEY`, or else the system keychain (macOS Keychain or the Secret Service: service `tasknotes`, account `agent-key`; Windows Credential Manager comes with Ticket 06).
  - The address is `TASKNOTES_URL`: `https://` only, or plain `http://` to the loopback address for tests.
  - The key goes only in the `Authorization` header and is never printed (`tasknotes_cli::remote`).
- **`tasknotes`** keeps every command and its JSON envelope by construction: it sends `{"args": […]}` to `POST /cli`, and the Account runs `tasknotes_cli::run_in_account`, the same code as a local run, on its own database.
  - `/cli` takes an Agent Key only and is always the interface `cli`. The database's own address has no CLI door.
  - A write goes through the write limit, the quota and the day's Snapshot, and reaches the change feed (`run_fed`). Reads (`list`, `get`, `history`, `notes`, `tasks`, `options`, `status`) skip the write limit, but count as AI requests like every CLI call.
  - `export json|markdown --out` writes the Account's JSON export here, through the core's own writer (`write_received_export`). It never holds a Note excluded from AI, and an existing destination is refused before anything is sent.
  - `backup` points to the Account's daily Snapshots on the website.
  - `access status` names the Account and where the key came from. `access grant` and `access revoke` answer `uses_agent_key` (exit 5) with a message about Agent Keys.
- **`tasknotes-mcp`** passes each JSON-RPC line to `POST /mcp`. It sets the protocol version from `initialize` and, from 2026-07-28, `Mcp-Method` and `Mcp-Name`. A refusal by the Worker (no key, 429, 507) becomes a JSON-RPC error for that request.
- **A gap found by the thin client:** the remote `/mcp` answered a message without `"jsonrpc": "2.0"`, which the local server refuses. It now answers 400 with -32600, tested in `tests/remote.rs`.
- **Audit:** a CLI change is recorded with the Account, the interface `cli` and the key's name. `audit list` shows them; `task_history` lists Progress Entries, which name nobody, as step C decided.
- **The existing suites against `wrangler dev`:** `test/thin.test.mjs` runs `cargo test` for `tasknotes-cli` and `tasknotes-mcp` with `TASKNOTES_TEST_URL`. Each test gets a fresh synthetic Account and its own Agent Key, made through the fake Google sign-in.
  - **CLI:** 28 of its 70 integration tests run against the Account.
  - **MCP:** 22 of its 58 run against it, 18 through the stdio bridge and 4 that test the protocol in-process.
  - **The rest return early (`local_only`):**
    - tests of the local file itself: the access file, Backups, SQLite locks and upgrades;
    - tests seeded through the desktop's store on that file.
    - What those rules do inside an Account is covered by the core's suite inside Durable Objects and the Worker tests, such as the ported privacy tests.
- **Evidence:**
  - `test/thin.test.mjs`: 5 tests. The two suites, plus three direct checks:
    - the audit, `access`, `backup`, and the quota (a write refused with `quota_exceeded`, a read still answered);
    - the export without excluded Notes, never overwriting;
    - `/cli` refusing no key, a website session, a wrong key, and the database address; the client refusing a non-key and a plain-HTTP remote address.
  - Unit tests: `tasknotes_cli::remote` (3), the bridge (2), core Base64 (1).
  - Three deliberate breaks each turned tests red: `/cli` not forcing the interface `cli`, CLI writes not counted, the export asking for excluded Notes.
  - Suites: core 538 and the conformance report, 354 inside Durable Objects, Worker 44, CLI 74, MCP 61, e2e 8, bench 3, Tauri 92. Wasm is 1.0 MB gzip, under the 3 MB budget.

### 2026-12-11 · Code review of the whole ticket

A two-axis review (standards and spec) of `origin/main...HEAD`, each finding checked against the code; the owner approved fixing all that was recommended.

- **The website cookie now rolls.** The session was extended in the Directory on use, but the browser got its cookie only at sign-in, so it would have dropped it 30 days later. Every answer to the website now sends the cookie again (`sign_in::renewed`).
- **A desktop session is never the website.** A device token sent as the cookie, or a website token sent as a Bearer token, is not signed in, so a desktop session cannot open Admin. Admin also checks for the interface `web`.
- **`/mcp` is always the interface `mcp`**, whatever header the client sends, as `/cli` is always `cli`.
- **Rules out of the Worker (ADR 0015):**
  - the quota check and its message are in `tasknotes_core::limits::quota_refusal`;
  - the feed name of a CLI call is `tasknotes_cli::feed_name`, checked by the core's `is_fed_name`;
  - the first call after a Restore is refused by `TaskStore::check_restore_epoch`, used by both the local MCP server and the Worker.
- **Admin** says Account Deletion, never Delete alone (GLOSSARY), and follows DESIGN.md: Notes yellow as the one voice, dark by default with the light mirror, sentence-case section labels.
- **Tidying:**
  - the token prefixes are constants in the Directory;
  - a display name and a key name share one check;
  - the Directory hashes with the core's `sha256_hex`;
  - `tasknotes_cli::remote::Connection` is now `Account`.
- **Moved on:** the Directory's `time_zone` column is filled in Ticket 03, with the Mac app's zone.
- **Kept as is:** the core's own Base64 decoder (the core has no `base64` crate, and its encoder is its own too), and `SignedIn`'s separate key fields.
