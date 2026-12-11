# 02: Accounts, sign-in, Admin and Agent Keys

**What to build:** Google sign-in that creates an Account (its own Durable Object), with the Sign-up Limit, the Waitlist, Admin, the privacy page, Account Deletion on request, quotas and rate limits. Agent Keys, the remote MCP at `/mcp`, and the CLI and stdio MCP become thin clients (spec: Accounts and the Operator, AI; ADR 0017, ADR 0018).

**Blocked by:** 01

**Status:** ready-for-agent. The owner creates the Google OAuth client and approves the first deploy (see Owner steps).

**Implementation:** in progress on `feat/batch6-02-accounts`. Steps A (Google sign-in, the Directory, the Sign-up Limit and Waitlist, web sessions), B (the desktop sign-in through a loopback code) and C (Agent Keys, the key's name in the audit) are done; see Comments.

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

