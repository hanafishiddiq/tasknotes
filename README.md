# Tasknotes

A local-first macOS desktop app for tasks and notes, with a machine-friendly interface for trusted AI tools.

> **Project stage (2026-10-13):** Tickets **01–03 are merged and implementation-complete**, following independent AI review and owner-authorized **source-only** merges; **04–18 remain unimplemented**. Native app release, live SQLite migrations, large-dataset performance and macOS release-quality verification are not yet approved.

## Agreed direction

- Tauri v2 desktop shell, React + TypeScript frontend, Rust core, SQLite persistence.
- Tasks organized in lists with tags, five priorities, progress notes, search, and keyboard-friendly interactions.
- By Newest or Custom, Task groups sort **In Progress → Ready → Completed**, sorting within each group; by Priority or Difficulty, unfinished Tasks mix by level and Completed stays below (ADR 0014).
- Tasks, notes, and lists can be moved to **Removed** and restored; routine deletion does not physically erase them.
- Standalone rich-text notes and optional links between notes and tasks.
- AI-accessible CRUD via local CLI/MCP, including an audit trail and opt-out for notes excluded from AI.
- Local backup/restore and JSON/Markdown export.
- Fast, accessible UI with light micro-interactions and quiet, default-on audio that can be disabled.
- Performance to be *tested* with 50,000 tasks and 10,000 notes, not presumed.

## Engineering approach

Follow the locally installed Matt Pocock skill workflow: **grill-with-docs → to-spec → to-tickets → implement (TDD) → code-review**. Prefer deep, testable modules and narrow interfaces over unnecessary abstraction. Local Markdown issue tracking is the agreed issue-tracker model.

## Ticket 01: run the desktop preview

The first vertical slice implements **create, list, expand/edit and persistent local Tasks**. Every new Task starts in **Ready**, at **Medium** priority and **0%** progress. Subsequent stacked Tickets 02–03 add three work statuses, five priorities, fixed ordering, 0–100% progress, Next Step and dated Progress Entries. Notes, global search, ambient audio and AI integrations remain future tickets.

Required: macOS with Xcode Command Line Tools, Node.js, pnpm, and Rust (`cargo` available in PATH).

```bash
pnpm install --frozen-lockfile
pnpm tauri dev
```

The application uses a local SQLite file inside the OS-managed Tauri application-data directory (bundle identifier `store.adamaja.tasknotes`). **Do not store personal Task data in the repository.** The initial Task list fetches no more than 50 Tasks and exposes a Load More button for pagination.

### Development tests

```bash
pnpm typecheck
pnpm test
pnpm build
cargo test --manifest-path crates/tasknotes-core/Cargo.toml
cargo fmt --manifest-path crates/tasknotes-core/Cargo.toml --all -- --check
pnpm tauri build --debug --bundles app --no-sign --ci
```

The current development branch uses SQLite **schema v3**: a Task keeps its editable Next Step, while dated Progress Entries live in an indexed, append-only table loaded lazily in pages. The migration is forward-only; **back up the database before upgrading** because older Ticket 01/02 binaries reject newer schemas.

For an isolated debug run against synthetic data, create a temporary directory and set `TASKNOTES_DEV_DATA_DIR` before starting `pnpm tauri dev` or the debug app binary. This override exists **only in debug builds**; release builds always use the standard private app-data directory. Keep database, backups and generated logs out of the public repository.

See [planning decisions](docs/planning/DECISIONS.md) and [domain terms](GLOSSARY.md).

**Planning complete:** [Approved v1 specification](.scratch/tasknotes-v1/spec.md) · [18 implementation tickets](.scratch/tasknotes-v1/README.md) · [Architectural decisions](docs/adr/). Tickets 01, 02 and 03 were separately authorized and merged to `main` on 2026-10-13 in dependency order; see [integration evidence](docs/qa/tickets-01-03-postmerge-2026-10-13.md). Additional feature tickets require separate implementation authorization.

## The Worker (batch 6, in development)

Online Accounts (ADR 0015, 0016) run each Account's database as a SQLite-backed Cloudflare Durable Object holding `tasknotes-core`, compiled to wasm. The Worker in `crates/tasknotes-worker` only routes; every rule stays in the core. It runs locally in `wrangler dev` and is **not deployed**: its `wrangler.toml` has no route and no workers.dev address, and a deploy waits for the owner's "ya".

| Address | What it does |
|---|---|
| `POST /v1/db/<id>/commands` | Runs one command envelope `{command, args, read_revision, client_change_id}` in one transaction, and answers its outcome. A repeated `client_change_id` is answered from the first result. |
| `GET /v1/db/<id>/rows` | Lists the tables a copy is built from, with the current feed sequence. |
| `GET /v1/db/<id>/rows?table=<t>&after=<key>&limit=<n>` | Reads one page of a table, in key order. |
| `GET /v1/db/<id>/feed?after=<seq>` | A hibernating WebSocket. It sends every change-feed entry after `seq`, then `caught_up`, then each new entry as it is applied. A reader that is too far behind, or that read before a Restore, gets `resync`. |
| `POST /v1/db/<id>/images?task=&id=&client_change_id=&read_revision=` | Takes an image's bytes (PNG, JPEG, GIF or WebP, at most 10 MB), keeps them in R2 and records the image once. |
| `GET /v1/db/<id>/images/<image>` | An image's bytes. `PUT` gives the bytes of an image a loaded Snapshot names, taken only when they match it exactly. |
| `GET /v1/db/<id>/export.json` | The JSON export, with every image in Base64. |
| `GET` / `POST /v1/db/<id>/snapshots` | Lists the Snapshots, or takes a Manual one. A Daily one is taken before each day's first change. |
| `GET /v1/db/<id>/snapshots/<snapshot>` | Downloads one Snapshot. |
| `POST /v1/db/<id>/snapshots/<snapshot>/restore` | Keeps a Pre-restore Snapshot, then restores, under the glossary's Restore rules. Every copy rebuilds. |
| `POST /v1/db/<id>/import` | Loads a Snapshot into an Account that holds nothing yet, byte for byte. |

Sign-in (Ticket 02, ADR 0017) is Google's:

| Address | What it does |
|---|---|
| `GET /signin` | Starts a Google sign-in (OpenID Connect, `openid email profile`, PKCE, state and nonce). |
| `GET /auth/callback` | Google's answer. It opens the Account, creates one while the Sign-up Limit allows it, or adds the address to the Waitlist. A new website session is an HTTP-only, Secure, SameSite=Lax cookie for a rolling 30 days. |
| `GET /signin?port=<p>&challenge=<sha256 hex>` | A desktop app's sign-in: after Google, the browser goes to `http://127.0.0.1:<p>/?code=tnc_…`, a one-time code (a minute, used once). |
| `POST /v1/device/session` | `{code, verifier}`: the app trades the code, with the secret whose SHA-256 it sent, for a device session (`Authorization: Bearer tns_…`, the interface `desktop`). |
| `POST /signout` | Ends that session only. |
| `GET` / `PATCH /v1/me` | The signed-in Account, or a change of its display name. |
| `GET` / `POST /v1/keys`, `DELETE /v1/keys/<id>` | The Account's Agent Keys (ADR 0018), for its own sessions only. A new key's secret (`tnk_…`) is in that one answer; only its SHA-256 is kept. |

- The Directory of Accounts, sessions, the Sign-up Limit (1 until the website ships) and the Waitlist live in a second Durable Object, `Directory` (`tasknotes_core::directory`).
- A session opens its own Account's database only. The website's cookie is the interface `web`, whatever the client sends; with it, a change and the feed socket must come from the website's own origin.
- Configuration: `GOOGLE_CLIENT_ID` and `PUBLIC_ORIGIN` are variables and `GOOGLE_CLIENT_SECRET` a secret, set by the owner at deploy. The tests point `GOOGLE_AUTH_URL`, `GOOGLE_TOKEN_URL` and `GOOGLE_ISSUER` at a fake Google on the loopback address.

`POST /mcp` is the remote MCP (ADR 0018): stateless Streamable HTTP with the local `tasknotes-mcp`'s own tools, schemas and envelopes, for protocol versions 2024-11-05 to 2026-07-28. Only an Agent Key opens it. Claude Code: `claude mcp add --transport http tasknotes <origin>/mcp --header "Authorization: Bearer tnk_…"`; claude.ai: a custom connector with the API key sent as `Authorization: Bearer`. A tool's change reaches the change feed like a command, and the first call through a key after a Restore answers `database_restored`.

**The CLI and the stdio MCP with an Agent Key** are thin clients of the Account (ADR 0018). Each takes the key from `TASKNOTES_AGENT_KEY`, or else from the system keychain. It takes the Account's address from `TASKNOTES_URL`: `https://` only, or plain `http://` to the loopback address for tests.
- On macOS, store the key with `security add-generic-password -s tasknotes -a agent-key -w`, which asks for it, so it never lands in the shell history. On Linux the Secret Service holds it: `secret-tool store --label="Tasknotes Agent Key" service tasknotes account agent-key`.
- `tasknotes` keeps its commands and JSON output. It sends each command to `POST /cli` (an Agent Key only, always the interface `cli`), where the Account runs it on its own database.
  - `export` writes the Account's export here, without Notes excluded from AI.
  - `backup` points to the Account's own Snapshots.
  - `access grant` and `access revoke` point to Agent Keys.
- `tasknotes-mcp` passes each JSON-RPC message to `POST /mcp`. Neither program keeps a copy of the data.
- An Agent Key is the only way in (Ticket 03). The local data directory both programs once opened is retired: `--data-dir` and `TASKNOTES_DATA_DIR` are refused with a message pointing to Agent Keys, and so is any command run without a key. Make keys in the Mac app under Settings, Agent Keys, or on the website.

An Agent Key (`Authorization: Bearer tnk_…`) acts as the interface `mcp`, or `cli` when the request says `X-Tasknotes-Interface: cli`, never as the person's own window. It reaches its own Account only, and a revoked key is refused at once. Keys travel in that header only, never in an address.

The API tests build the Worker with `--features dev-token`, which also takes a bearer token equal to `TASKNOTES_DEV_TOKEN` in a local `.dev.vars` (never committed) with any interface, to reach a fresh database per test. A normal build has no such code.

Every Audit Entry names the Account that acted and, for an AI change, the Agent Key's name (schema v34).

**Admin** at `/admin` is for the Operator only: the website session of the Account whose email is `OPERATOR_EMAIL`, a secret set at deploy and never in the repository. Anyone else, an Agent Key or a desktop session finds nothing (404).
- It shows each Account's email, name, dates, storage and quota, the Waitlist, the Sign-up Limit, the Operator log and the Operator's own Agent Keys. It shows nobody's content: a test checks every answer for content fields.
- Account Deletion shows what will be erased, and needs the Account's email typed. It then erases the Account's Durable Object and its R2 prefix (image bytes and Snapshots). The Operator log keeps counts only.
- Its JSON is under `/admin/api/`.

**`/privacy`** says in plain language what is kept, where, who can reach it and how to ask for deletion. The deletion contact is `OPERATOR_CONTACT`, also set at deploy. Every sign-in page links to it.

**Quota:** each Account has 1 GB by default, counting its database and its images' bytes but not its Snapshots. A write that would pass the quota is refused with 507 `quota_exceeded` and a plain message; nothing stored is touched.

**Rate limits** are answered with 429 `rate_limited` and `Retry-After`:
- sign-ins started per address: `SIGN_IN_LIMIT` per 10 minutes, default 20;
- signed-in requests per address: `REQUEST_LIMIT` a minute, default 1,200;
- writes per Account: `WRITE_LIMIT` a minute, default 600;
- AI requests per Account: `AI_LIMIT` a minute, default 300.

The counts live in the memory of the Durable Object that keeps them, so they start again when Cloudflare restarts it.

Rows, the feed, image bytes and Snapshots carry every Note, including those excluded from AI. Only `desktop` and `web` may read them. Image bytes and Snapshots go to an R2 bucket bound as `FILES`; in `wrangler dev` it is Miniflare's local bucket.

A panic inside the core answers `500 {"ok": false, "error": {"code": "internal"}}` at once and saves nothing (`src/entry.mjs`); the next request runs normally. Each database keeps the Account's IANA time zone (`set_time_zone`), which decides its calendar days.

Needs the `wasm32-unknown-unknown` Rust target, `worker-build` 0.9 (`cargo install worker-build --version 0.9.0`) and Node.js.

```bash
cd crates/tasknotes-worker && npm install && npm test   # the API, sign-in, MCP, Admin, limits, and the CLI and MCP suites as thin clients, in wrangler dev
npm run bench                                          # the 5,000-Task numbers, in wrangler dev
cd ../tasknotes-do-harness && npm install && npm test   # the core inside a Durable Object, compared with a file
```

## Privacy

This repository is public, **but user tasks, notes, SQLite databases, backups, private exports, secrets, and ambient audio assets with unverified redistribution rights must never be committed**. Never use real personal content in fixtures or screenshots. Development samples must be synthetic.

## Scope

Tickets 01–03 now supply persistent Task CRUD, status/priority sorting, Next Step, and append-only progress history in `main`. Owner-operated native create/edit/restart and repeated synthetic WKWebView E2E passed; the manual OS sorting-picker interaction was not separately verified. Tickets 04–18 are future work. Ordinary Tasknotes is owner-reported smooth; [Issue19 QA-only lag pursuit](.scratch/tasknotes-v1/issues/19-native-interaction-lag.md) was stopped without claiming a root-cause fix.
