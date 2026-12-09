# 06: Windows app, download page and releases

**What to build:** The Tauri app built for Windows with its Windows-specific pieces, release builds for Mac and Windows from GitHub Actions, in-app updates, and the public download page (spec: Clients, Distribution; owner Q4, Q16).

**Blocked by:** 04 (can run beside 05)

**Status:** ready-for-agent. The first public release needs the owner's "ya".

**Implementation:** not started

## Acceptance criteria

- [ ] **Windows build.**
  - The app builds and runs on Windows 10 and 11 (x64).
  - Data folder under `%APPDATA%`, and the device session in Windows Credential Manager.
  - Tray icon in the notification area, the global Quick Capture shortcut with `Ctrl`, and the words from `platform.rs`.
  - Pomodoro notifications (Start break / Count overtime / Start focus) through Windows toast notifications, so the macOS `UNUserNotificationCenter` path has a Windows twin behind one interface.
  - Window placement works across monitors and DPI scales.
  - The Assignee notification of Ticket 05 also fires on Windows.
- [ ] **Time zone on Windows.** Dates and Pomodoro "today" follow the Account time zone. A test pins a non-UTC zone.
- [ ] **CLI and stdio MCP** build for Windows and keep the key in Credential Manager.
- [ ] **Releases.**
  - A version tag builds the Mac universal app and the Windows NSIS installer in GitHub Actions and publishes them to GitHub Releases of the public repository.
  - The Mac bundle is re-signed ad hoc (`codesign --force --deep -s -`) and `codesign --verify` passes before it is packaged: the `tauri build` bundle's ad-hoc seal is broken (seen on 2026-12-09).
  - The Tauri updater (its own free signing key, kept in GitHub secrets) offers updates in the app, and installs them only when the person agrees.
- [ ] **Download page** at `/download`:
  - Links the latest release for Mac and Windows, with sizes.
  - Explains "Open Anyway" on macOS and "More info → Run anyway" for SmartScreen, with plain screenshots of synthetic data.
  - States that signing comes with the official launch.
- [ ] **Checked on a real Windows machine or VM:** install, sign in, Quick Capture, a Pomodoro notification, an update from one test release to the next. Checked on a second Mac account: download, Open Anyway, sign in.

## Owner steps

- "Ya" for the first public release.
- Creating the updater signing key is a new secret: the agent prepares it and the owner approves storing it in GitHub secrets.

## Comments
