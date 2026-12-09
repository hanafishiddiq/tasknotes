# Shared local-first application core

Status: accepted (2026-10-11)

Tasknotes will be a local-first desktop application whose business rules and SQLite access are provided by a shared Rust application core. The React/Tauri UI, local CLI, and MCP adapter will call that core rather than implementing independent task/notes rules or editing SQLite directly. We chose this over separate frontend and agent implementations because consistent validation, ordering, audit, and concurrency guarantees matter when both humans and AI perform CRUD; it also avoids a permanently listening local HTTP service. Consequence: UI and AI adapters need stable, versioned contracts and compatible core delivery even when the desktop window is closed.

**Amended (2026-12-09, batch 6, not built yet):** the same core also runs online, as each Account's database in a Cloudflare Durable Object, and on every device as its Device Copy (ADR 0015, ADR 0016). "Local-first" now describes how screens answer, from the Device Copy; the record is the Account online. One core for every interface still holds.
