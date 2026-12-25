# 04: Website and phone

**What to build:** The same React app served at `tasknotes.adamaja.store`, with the core in wasm and a Device Copy in the browser, a phone layout, and an installable home-screen icon. This is the "website" Task (spec: Clients; ADR 0016).

**Blocked by:** 03

**Status:** ready-for-human (built 2026-12-25; the merge, the deploy and the check on real phones need the owner). Each production deploy needs the owner's "ya"; when the website ships, the Operator raises the Sign-up Limit from 1 to 10.

**Implementation:** branch `feat/batch6-04-website`. How it is built is in ADR 0016 ("The website") and DESIGN.md ("The website on a phone").

## Acceptance criteria

- [x] **Web transport.**
  - The core is compiled to wasm and runs in a Web Worker, with SQLite in the Origin Private File System (rusqlite ≥ 0.38 + `sqlite-wasm-rs`).
  - The same Pending Change, feed and Offline behaviour as Ticket 03, sharing its tests through the transport seam.
  - If OPFS proves unworkable in a target browser, the in-memory fallback is used for that browser and recorded in Comments.
- [ ] **Browsers.** Works in current Safari (macOS and iOS), Chrome (desktop and Android) and Firefox. The first screen appears before a 5,000-Task Account has fully arrived.
- [x] **Feature parity with the Mac app**, desktop-only features excepted:
  - Tasks, Lists, Notes, Removed, Settings, keyboard shortcuts (⌘ on Mac, Ctrl elsewhere), light and dark, Undo.
  - Bulk Change approval.
  - Agent Keys in Settings.
  - Pomodoro history read only.
- [x] **Phone layout** below 768 px:
  - the sidebar is a drawer;
  - Task rows keep check, title, priority symbol and Progress;
  - an open Task is a full-screen sheet;
  - tap targets are at least 44 px, with no sideways scroll at 375 px;
  - camera or library photos go into a Task's notes;
  - the editor works with the on-screen keyboard.
  - Axe checks pass at 375 px and 1280 px.
- [x] **Installable.** A manifest and icons make it installable to a home screen.
- [x] **Security headers.** A content security policy as strict as the desktop one except for what the web build needs and nothing more: `'wasm-unsafe-eval'` for the core, `connect-src` to its own origin and `wss:` to its own host, `blob:` images. No inline scripts.
- [x] **Measured and recorded** (locally; a real phone is still to be measured after a deploy)**:** first screen time on a mid-range phone, list page and feedback from the Device Copy, and remote change latency, all within the spec budget.
- [ ] **Real browsers.** Checked on a real phone browser and a desktop browser against a preview deployment, with screenshots of synthetic data only.

## Comments

### 2026-12-25: built and tested locally

- **Offline follows Ticket 07**, which was decided after this ticket was written: every edit is taken while Offline, where the browser keeps the copy in files.
- **The in-memory fallback.** Where a browser gives a page no files, or another tab holds them, the tab works from a copy in memory. Seen in: a private window (Playwright's WebKit without a profile answers `UnknownError` to `navigator.storage.getDirectory`), and a second tab in sight at the same time. Past the grace such a tab is read only, and the browser asks before closing it while a change waits. WebKit with a profile on disk keeps files like the others.
- **New task is ⌥N** (Alt+N) on the website: browsers keep ⌘N and Ctrl+N for a new window and the page never hears them. Settings and the palette say so.
- **Not there:** opening the website with no network at all. It needs a service worker, which this ticket does not ask for.
- **Pomodoro** shows the focus record without a timer.
- **Bulk Change requests** now show as soon as the Account's feed brings them, on the Mac too; before, the window asked every 30 seconds.
- **On a phone**, the "Undo" bar lies under an open Task's sheet until the sheet is closed.

**Tested** (`npm run test:website` in `crates/tasknotes-worker`, the CI job `website`): Chromium, Firefox and WebKit, headless, against `wrangler dev` with a fake Google.

- One Account in two browsers and two tabs.
- A network cut under the page, WebSocket included, then mended.
- The phone layout at 375 px, dark and light: Axe with contrast, 44 px targets, no sideways scroll, Back, a photo into a Task's notes and back after a reload.
- 1280 px: Axe, export, sign-out, Undo, Removed, an Agent Key, a Bulk Change approved.
- In Chromium, a held finger that moves a Task.
- Another Account signed in to the same browser: the first Account's waiting change is kept, and sent once its person is back.
- A second tab takes over the kept copy once the first closes, and a Note typed just before closing its tab is kept: the page writes it to `localStorage` before the worker goes, and the next page saves it once.

**Measured** (`npm run bench:website`, a synthetic 5,000-Task Account, Chromium headless on the owner's Mac against `wrangler dev`). The phone numbers slow the page's CPU 4 times and the line to 1.2 MB a second with 150 ms there and back; the Web Worker that holds the copy is not slowed, so a real phone is slower than this.

| What | Measured | Budget |
| --- | --- | --- |
| First Tasks on a phone, nothing kept | 3.8 s, while the whole Account takes 11.9 s | shown before it has all arrived |
| First Tasks on a phone, from the kept copy | median 252 ms, highest 271 ms | |
| A page of the list | p95 2.9 ms | 50 ms |
| A check, until its row shows it | p95 48 ms, highest 113 ms | 100 ms |
| Another client's change, until it shows | p95 35 ms, without a real network | 1 s |
| Frames while scrolling | median 16.7 ms, p95 17.3 ms (headless, scripted) | about 60 FPS |

**`/code-review`** and the tests written after it (2026-12-25): ten bugs fixed. The worst dropped waiting changes when another Account was signed in to the same browser; the Worker now answers `other_account`, and the change waits. Three came from the tests: a Task opened while the Account was still arriving said "Image not found" for its photo; leaving a page waited for the rain sound to fade before it saved the open Note, and a browser that had kept about eight Accounts' files opened the next Account in memory only.

**Still needs the owner:** a deploy, then real Safari on an iPhone and Chrome on Android (files kept, the on-screen keyboard, camera, adding to the home screen), and scrolling by a real finger.
