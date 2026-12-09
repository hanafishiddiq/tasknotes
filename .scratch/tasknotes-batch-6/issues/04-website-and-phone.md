# 04: Website and phone

**What to build:** The same React app served at `tasknotes.adamaja.store`, with the core in wasm and a Device Copy in the browser, a phone layout, and an installable home-screen icon. This is the "website" Task (spec: Clients; ADR 0016).

**Blocked by:** 03

**Status:** ready-for-agent. Each production deploy needs the owner's "ya"; when the website ships, the Operator raises the Sign-up Limit from 1 to 10.

**Implementation:** not started

## Acceptance criteria

- [ ] **Web transport.**
  - The core is compiled to wasm and runs in a Web Worker, with SQLite in the Origin Private File System (rusqlite ≥ 0.38 + `sqlite-wasm-rs`).
  - The same Pending Change, feed and Offline behaviour as Ticket 03, sharing its tests through the transport seam.
  - If OPFS proves unworkable in a target browser, the in-memory fallback is used for that browser and recorded in Comments.
- [ ] **Browsers.** Works in current Safari (macOS and iOS), Chrome (desktop and Android) and Firefox. The first screen appears before a 5,000-Task Account has fully arrived.
- [ ] **Feature parity with the Mac app**, desktop-only features excepted:
  - Tasks, Lists, Notes, Removed, Settings, keyboard shortcuts (⌘ on Mac, Ctrl elsewhere), light and dark, Undo.
  - Bulk Change approval.
  - Agent Keys in Settings.
  - Pomodoro history read only.
- [ ] **Phone layout** below 768 px:
  - the sidebar is a drawer;
  - Task rows keep check, title, priority symbol and Progress;
  - an open Task is a full-screen sheet;
  - tap targets are at least 44 px, with no sideways scroll at 375 px;
  - camera or library photos go into a Task's notes;
  - the editor works with the on-screen keyboard.
  - Axe checks pass at 375 px and 1280 px.
- [ ] **Installable.** A manifest and icons make it installable to a home screen.
- [ ] **Security headers.** A content security policy as strict as the desktop one except for what the web build needs and nothing more: `'wasm-unsafe-eval'` for the core, `connect-src` to its own origin and `wss:` to its own host, `blob:` images. No inline scripts.
- [ ] **Measured and recorded:** first screen time on a mid-range phone, list page and feedback from the Device Copy, and remote change latency, all within the spec budget.
- [ ] **Real browsers.** Checked on a real phone browser and a desktop browser against a preview deployment, with screenshots of synthetic data only.

## Comments
