---
name: Tasknotes
description: A local-first task and progress workspace dressed in Apple Notes' flat grays and Notes yellow, dark by default.
colors:
  ink-gray-canvas: "#1e1e1e"
  graphite-sidebar: "#282828"
  hover-gray: "#2c2c2c"
  sidebar-hover-yellow: "#4c4424"
  folder-selected-gray: "#444444"
  muted-gold-selection: "#67551a"
  selection-text: "#ffffff"
  field-gray: "#2a2a2a"
  hairline: "#353535"
  text-primary: "#ececec"
  text-secondary: "#b2b2b7"
  text-tertiary: "#98989d"
  notes-yellow: "#ffd60a"
  notes-yellow-text: "#ffd60a"
  accent-ink: "#1e1e1e"
  alert-red: "#ff6b61"
  caution-orange: "#ffa53d"
  focus-ring: "rgba(255, 214, 10, 0.7)"
  light-paper-canvas: "#ffffff"
  light-sidebar: "#f0f0ef"
  light-hover: "#f4f4f3"
  light-sidebar-hover-yellow: "#fbeca0"
  light-folder-selected: "#dcdcdb"
  light-butter-selection: "#ffe27a"
  light-selection-text: "#1d1d1f"
  light-field: "#f4f4f3"
  light-hairline: "#e4e4e2"
  light-text-primary: "#1d1d1f"
  light-text-secondary: "#55555a"
  light-text-tertiary: "#68686d"
  light-ochre-accent: "#b58500"
  light-ochre-text: "#7f5b00"
  light-accent-ink: "#1d1d1f"
  light-alert-red: "#d1281c"
  light-caution-orange: "#b45200"
  light-focus-ring: "#8a6400"
typography:
  headline:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "22px"
    fontWeight: 700
    letterSpacing: "-0.01em"
  title:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "20px"
    fontWeight: 700
    lineHeight: 1.3
    letterSpacing: "-0.01em"
  title-small:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "15px"
    fontWeight: 600
  body-page:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.5
  body:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.4
  body-strong:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "13px"
    fontWeight: 700
    lineHeight: 1.4
  label:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "12px"
    fontWeight: 400
  label-strong:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "12px"
    fontWeight: 700
  section-label:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "11px"
    fontWeight: 700
  timer:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "68px"
    fontWeight: 300
    letterSpacing: "-0.02em"
  rail-label:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "10px"
    fontWeight: 400
  timer-button:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
    fontSize: "14px"
    fontWeight: 600
rounded:
  hair: "2px"
  xs: "5px"
  sm: "6px"
  row: "7px"
  md: "8px"
  mark: "3px"
  capsule: "13px"
  task-line: "14px"
  pill: "18px"
  full: "50%"
spacing:
  xxs: "4px"
  xs: "6px"
  sm: "8px"
  row: "10px"
  md: "12px"
  lg: "16px"
  xl: "20px"
  xxl: "24px"
  tail: "72px"
components:
  button:
    textColor: "{colors.text-secondary}"
    typography: "{typography.body}"
    rounded: "{rounded.sm}"
    padding: "0 12px"
    height: "28px"
  button-hover:
    backgroundColor: "{colors.hover-gray}"
    textColor: "{colors.text-primary}"
  button-small:
    typography: "{typography.label}"
    padding: "0 10px"
    height: "26px"
  button-remove:
    textColor: "{colors.alert-red}"
  button-remove-hover:
    backgroundColor: "color-mix(in srgb, {colors.alert-red} 8%, {colors.ink-gray-canvas})"
    textColor: "{colors.alert-red}"
  button-primary:
    backgroundColor: "{colors.notes-yellow}"
    textColor: "{colors.accent-ink}"
    rounded: "{rounded.sm}"
    padding: "0 12px"
    height: "28px"
  button-primary-disabled:
    backgroundColor: "{colors.field-gray}"
    textColor: "{colors.text-tertiary}"
  icon-button:
    textColor: "{colors.text-secondary}"
    rounded: "{rounded.sm}"
    width: "32px"
    height: "28px"
  folder:
    textColor: "{colors.text-primary}"
    typography: "{typography.body}"
    rounded: "{rounded.sm}"
    padding: "0 8px"
    height: "28px"
  folder-hover:
    backgroundColor: "{colors.sidebar-hover-yellow}"
  folder-selected:
    backgroundColor: "{colors.folder-selected-gray}"
  task-row:
    textColor: "{colors.text-primary}"
    typography: "{typography.body}"
    rounded: "{rounded.row}"
    padding: "8px 10px"
  task-row-hover:
    backgroundColor: "{colors.hover-gray}"
  task-row-new:
    backgroundColor: "color-mix(in srgb, {colors.sidebar-hover-yellow} 50%, {colors.ink-gray-canvas})"
  task-row-selected:
    backgroundColor: "{colors.muted-gold-selection}"
    textColor: "{colors.selection-text}"
  property-capsule:
    backgroundColor: "{colors.field-gray}"
    textColor: "{colors.text-secondary}"
    typography: "{typography.label}"
    rounded: "{rounded.capsule}"
    padding: "4px 10px"
    height: "26px"
  capture-row:
    typography: "{typography.body-strong}"
    rounded: "{rounded.md}"
    padding: "8px 10px"
  capture-row-focus:
    backgroundColor: "{colors.hover-gray}"
  progress-number:
    backgroundColor: "{colors.field-gray}"
    rounded: "{rounded.xs}"
    padding: "2px 6px"
  progress-note-input:
    backgroundColor: "{colors.field-gray}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.sm}"
    padding: "6px 8px"
---

# Design System: Tasknotes

## Overview

**Creative North Star: "The Notes Folder, Played Straight"**

Tasknotes wears Apple Notes' design language without irony or reinterpretation: a flat graphite folder sidebar, one quiet content column, bold one-line titles over gray second lines, inset hairline separators, and Notes yellow as the only voice of color. It is built to sit beside an editor and terminal for a whole working day, so the surface is calm, dense and small-typed (13px base), and nothing on it competes for attention without carrying state.

Dark is the default appearance (`data-theme="dark"` on `<html>`), with a light appearance that mirrors it on white paper and a pale warm-gray sidebar. The user switches from the bottom of the sidebar or picks Dark, Light or Match system in Settings; the choice persists per window in `localStorage` under `tasknotes.theme` (`dark`, `light` or `system`), Match system follows `prefers-color-scheme` live, and the app falls back to dark when storage is unavailable. Both themes share every rule in this file; only token values change.

The world borrows Notes' palette, type and density but not its window chrome: there are no traffic lights, title-bar blur or vibrancy, because the product is meant to travel to other platforms. It refuses the SaaS dashboard vocabulary outright: no hero, no cards, no gradients, no colored badges.

**Key Characteristics:**
- Flat tonal layering: canvas, sidebar and hover grays do all the depth work; there are no shadows.
- One accent family (Notes yellow) reserved for state and the single primary action.
- Notes list cells: bold title, gray second line, metadata right-aligned as plain colored text.
- Inline expansion: the selected row turns gold and opens a Notes-style page beneath it, one at a time.
- System font at 13px, bold for hierarchy, tabular numerals wherever numbers align.

## Colors

Neutral grays carry everything; a single yellow, split by theme into fill and text strengths, marks state and action.

### Primary
- **Notes Yellow** (`notes-yellow`; light: **Ochre Accent** `light-ochre-accent`): fills and strokes. Folder icons in the sidebar, the in-progress status ring and its center dot, the completed status disc, the progress track fill, the primary button fill, the Next Step field's focused underline, and on the Pomodoro page the spent arc of the ring, the cycle beads, today's session marks and the pill that waits for the person.
- **Notes Yellow Text** (`notes-yellow-text`; light: **Ochre Text** `light-ochre-text`): accent as running text. Tags (`#tag`) and inline text links in progress history. In dark it equals the fill; in light it is a darker ochre so small text passes contrast on white.
- **Accent Ink** (`accent-ink`; light `light-accent-ink`): text and check glyphs set on a yellow fill.
- **Muted Gold Selection** (`muted-gold-selection`, with `selection-text`; light: **Butter Selection** `light-butter-selection` with `light-selection-text`): the expanded/selected task row, Notes' own selected-note highlight. Everything inside the selected row (title, subtitle, metadata, status ring) inherits the selection text color.

### Secondary
- **Caution Orange** (`caution-orange`; light `light-caution-orange`): High and Very High priority, "Due today", and the metadata guard hint under the editor.
- **Alert Red** (`alert-red`; light `light-alert-red`): "Overdue", error banners, inline errors, and the Move to Removed button on an open Task (owner decision 2026-11-11).

### Style colours
Twelve named colours a person may give a List's or Note Folder's sidebar icon (`--style-<key>` in App.css; keys from `crates/tasknotes-core/src/style.json`): red, orange, yellow, green, mint, teal, cyan, blue, indigo, purple, pink, brown, after Apple's system colours. Each theme has its own value, at least 3:1 (WCAG AA for a graphical object) on the sidebar, sidebar hover yellow and folder-selected gray, and 4.5:1 on the plain sidebar; `src/style-picker.test.tsx` checks every pair. They colour only that icon (and the picker's swatches and preview), never text or fills.

### Neutral
- **Ink Gray Canvas** (`ink-gray-canvas`; light **Paper** `light-paper-canvas`): the main content background and `theme-color`.
- **Graphite Sidebar** (`graphite-sidebar`; light `light-sidebar`): the folder sidebar, one step lighter than the canvas in dark, one step grayer in light.
- **Hover Gray** (`hover-gray`; light `light-hover`): hover on rows, folders and buttons; also the background of the focused capture row and error banner.
- **Folder Selected Gray** (`folder-selected-gray`; light `light-folder-selected`): the current sidebar folder; also the scrollbar thumb.
- **Sidebar Hover Yellow** (`sidebar-hover-yellow` `#4c4424`, a dimmed Notes yellow; light `light-sidebar-hover-yellow` `#fbeca0`, pale butter) — CSS `--side-hover`: hover and keyboard focus on every sidebar entry (All tasks, Inbox, Settings, Pomodoro (the Pomodoro page), Removed, the appearance toggle, Lists and Note Folders; owner decision 2026-11-09), and the fill behind the hover action icons of Lists and Note Folders. Disabled entries never take it. Half of it over the canvas is the New Task mark on Task rows (batch 3, Ticket 02). Opaque, so it can cover text. Primary text on it is 8.3:1 dark and 14:1 light; secondary text and the tertiary action icons stay above AA. It never replaces the current folder's gray: a hovered current folder stays gray.
- **Field Gray** (`field-gray`; light `light-field`): property capsules, the progress number box, the progress note textarea, the disabled primary button.
- **Hairline** (`hairline`; light `light-hairline`): every 1px separator and border, and the empty progress track.
- **Text Primary / Secondary / Tertiary** (`text-primary`, `text-secondary`, `text-tertiary` and light counterparts): titles and values / second lines, metadata and quiet controls / counts, dates, placeholders and section labels.
- **Focus Ring** (`focus-ring`; light `light-focus-ring`): translucent yellow for every `:focus-visible` outline.

### Named Rules
**The One Voice Rule.** Yellow is the only hue that appears without a state reason. It marks folders, status, tags, progress, the selected row and the one primary button. Never use it for decoration, headings or borders. Two exceptions: a Style the person chose, as a List's or Note Folder's sidebar icon may take one of twelve Style colours (owner decision 2026-11-09), and the app never colours anything else with them; and Move to Removed on an open Task, whose label and icon are Alert Red at rest so it stands apart from Save (owner decision 2026-11-11).

**The Split Accent Rule.** In light appearance the accent has three jobs with three values: fills and rings use the ochre accent, accent-colored text uses the darker ochre text, and anything placed on a yellow fill uses near-black accent ink. Never set small text in the fill value. Two marks take the text value instead: rings, dots and the checked box on the sidebar-gray Pomodoro sheets (the Task picker, Silent), where the ochre fill measures 2.9:1; and the Overtime lap on the Pomodoro ring, which repeats the Overtime time in its colour.

**The Plain Text Status Rule.** Priority, deadline and tag metadata are colored text with an icon or `#` prefix, never filled badges. Priority always shows its icon and its label together (but for a phone's Task row, where only the icon fits: "The website on a phone"); color is a second channel, not the only one. Difficulty is never colored: it shows signal bars (one per level, Very easy to Very hard) with its label, so it is not read as a Priority, and a Task with No Difficulty shows no pill.

## Typography

**Display Font:** none; the world has no display tier.
**Body Font:** the platform system UI stack (`-apple-system`, BlinkMacSystemFont, SF Pro Text, Segoe UI, Roboto, Helvetica Neue, sans-serif).

**Character:** Notes' own voice: one family, small sizes, hierarchy made by weight (700 for titles and headings) and by stepping text color down rather than by size. Font synthesis is off and numerals are tabular wherever counts, percentages or dates stack.

### Hierarchy
- **Headline** (700, 22px, -0.01em): the page title ("All tasks", a List name), followed by a tertiary-gray count on the same baseline.
- **Title** (700, 20px, 1.3, -0.01em): the editable task title at the top of the expanded Notes page.
- **Title Small** (600, 15px): empty-state headings only.
- **Body Page** (400, 14px, 1.5): the task description and the Next Step field inside the expanded page.
- **Body** (400, 13px, 1.4): the base for everything: rows, folders, buttons. Row titles and group headings use **Body Strong** (700); completed row titles drop to 600 in secondary gray, and Won't Do titles are also struck through. The in-progress percentage in a row's second line is 500 in primary text.
- **Label** (400, 12px): metadata, folder counts, timestamps, history entries, small buttons. **Label Strong** (700, 12px) names editor fields ("Progress", "Next step") and the progress history heading.
- **Section Label** (700, 11px, sentence case, tertiary gray): sidebar group names, as Notes labels its account sections.
- **Timer** (300, 68px, -0.02em, tabular): the time in the Pomodoro page's ring, the one large type in the app. **Timer Button** (600, 14px) is that page's single pill. **Rail Label** (400, 10px, tabular, tertiary) marks the hours under its day rail.

### Named Rules
**The Weight Not Size Rule.** Hierarchy within a list comes from bold versus regular and from the three text grays. Do not add sizes between 13px and 20px for list content.

## Layout

The window first opens centred at 1120×740 (never smaller than 760×540); after that it opens at the size and place it was last left, kept in `window-place.json` beside the shell settings. The place is written within a second of a move or resize, so a crash keeps it too. Full screen is never brought back; a place whose title bar no connected screen fully shows below its menu bar and clear of its Dock (or one below the minimum) falls back to the centred default, and a size larger than its screen is cut to fit. The window starts hidden and shows once it is in place, so it never flashes at the default. A two-column shell: a resizable folder sidebar (260px by default, 210–400px) and a fluid main view. Its right edge is a 7px grab strip over the 1px sidebar line (column-resize pointer; a 1px focus-yellow line shows while hovered or dragged). The edge is a focusable `role="separator"`: the arrow keys step 10px, Home and End jump to the limits, and Return or a double-click goes back to 260px. A drag moves only the shell's `--sidebar-width` and commits the width once on release (or when the window loses focus); Escape during a drag puts the starting width back. The sidebar is never wider than the window minus 480px (but never below 210px), so the main view keeps room on narrow windows; this narrowing does not change the remembered width. The width is a per-device display preference in `localStorage` under `tasknotes.sidebarWidth`, not Tasknotes data; when storage is unavailable the default applies. The main view is a 52px toolbar (sort control and compose icon, right-aligned, hairline below) over a scrolling region whose content column is centered at a 720px maximum with 22px top, 24px side and 72px bottom padding. Inside the column, rows and headings share a 10px inner inset so titles, group headings and the capture row align on one left edge; the status ring column is 18px plus a 10px gap, so secondary content (separators, the expanded page) starts at 38px.

Vertical rhythm is tight: 1px between sidebar folders, 4px under group headings, 8px row padding, 16px under the capture row, 20px between status groups. Sorted by Priority or Difficulty (batch 5, ADR 0014), In Progress and Ready share one block with no visible heading (a screen-reader-only "Unfinished N" heading keeps the heading order), each row keeping its status ring and pill; the Completed group follows under its own heading. Newest and Custom keep the three status groups. The expanded editor caps its inner content at 600px.

### The website on a phone

Below 768px the website has a layout of its own (batch 6, Ticket 04): `src/lib/phone.ts` sets `data-phone` on the page and `src/web/phone.css` holds every rule. The Mac app never takes it; its window is never narrower than 760px.

- **One column.** The sidebar is a drawer (up to 320px, leaving at least 56px of the page) behind a Menu button at the left of every bar. An open Task is a sheet over the whole screen, with "‹ Tasks" held at the top. Notes show the list or the Note.
- **Closing.** The phone's Back, Escape, a tap outside and the control's own button all close what is on top; Back never leaves Tasknotes while something is open.
- **Fingers.** Every control answers within at least 44px, even where it is drawn smaller (a status ring is 22px in a 44px area). Fields are 16px, since Safari zooms the page into anything smaller. Task titles are 16px and wrap to two lines.
- **A Task row** keeps its check, title and Progress; Priority is its symbol alone, at the right of the title, still named for screen readers. What a row or a folder shows under the pointer is on the sheet, or on a line under the current folder. The arrow that opens a List or Note Folder is at the end of its row, so what is inside stays the further in.
- **Moving.** Hold a Task, List or folder for 0.4s, then drag it. A plain swipe scrolls.
- **The keyboard** shortens the page, so the line being written stays in view.
- **The dimmed page.** The drawer and the sheet are the one place with a dimmed backdrop (black at 45%): the page beside the drawer cannot be used, and says so. The No-Lift Rule still holds: no shadow.

## Elevation & Depth

Flat. Depth comes only from tonal steps: canvas, then sidebar, then hover, then field and selected grays, separated by 1px hairlines. No element casts a shadow. Inset rings (`inset 0 0 0 1px` or `1.5px`) are outlines, not elevation: the progress number box and the Pomodoro pill at hover, the hollow Pomodoro marks (the bead for the focus under way, a Stopped session's mark and dot) and the Task picker's search underline.

### Named Rules
**The No-Lift Rule.** Nothing floats. State is shown by a background step (hover, selected, focused capture) or a focus outline, never by shadow or translation.

## Shapes

Gently rounded rectangles at small radii, sized to their control: 5px for tiny icon actions and the progress number, 6px for buttons, folders and the focus outline, 7px for task rows, 8px for the capture row and banners, 13px capsules for editor properties, and true circles for status rings. Borders are rare; the only structural lines are the 1px sidebar edge, toolbar underline, inset row separators and the Next Step underline. Icons are Lucide outlines at 13-18px, inheriting text color except folder icons, which take the accent (or a List's or Note Folder's Style colour).

The app icon is a Notes-yellow status ring and check on graphite, with a slight gloss. `src-tauri/icons/icon-source.svg` is an opaque square on purpose: macOS 27 cuts such an icon to its own shape, but sets one with transparent margins small on a gray plate. Regenerate with `pnpm tauri icon src-tauri/icons/icon-source.svg`, then delete the `android` and `ios` folders and `64x64.png` it adds. The menu bar uses `tray.png`, a black template image from `tray-source.svg` (`-p 44`), so macOS can color it for the bar.

## Components

### Buttons
Quiet until needed; only the primary button carries a fill at rest, and only Move to Removed carries red text.
- **Shape:** gently rounded (6px), 28px tall (26px small).
- **Default:** transparent with secondary-gray text; hover steps to hover gray and primary text.
- **Primary:** Notes yellow fill with accent ink, weight 600. Hover keeps the fill and brightens it slightly (`brightness(1.05)`). Disabled primary becomes a field-gray box with tertiary text at weight 500 rather than a faded yellow.
- **Shortcut hint:** a Task Save button (Save changes, Save tags and deadline, Apply progress / Save progress update) ends with `⌘↵` in its own ink at 11px, weight 400, 6px after the label; screen readers hear it as "Command Return" (`aria-keyshortcuts="Meta+Enter"` plus a description), not as part of the name. The description's source carries `hidden`, so line-by-line reading never meets it; the hint drops while the button reads "Saving...". Ctrl+Return is a quiet alias, as for the app's other ⌘ shortcuts (`use-shortcuts.ts`): it works but is never shown or announced.
- **Remove:** Move to Removed at the end of an open Task is a small default button whose label and trash icon are Alert Red (batch 3, Ticket 01). Under the pointer it keeps the red and takes a faint red fill, 8% red over the canvas: more would drop the red label below 4.5:1 in light appearance. Removed stays reversible, so there is no dialog.
- **Icon button:** 32x28, secondary-gray icon, same hover as default.
- **Text link:** small accent-text label with no box (history "Load more", retry).

### Sidebar Folders
- **Style:** 28px rows, 8px inset, Lucide icon (17px) in the accent, name truncating, tabular count in tertiary gray pushed right (secondary on the current row).
- **Counts:** All tasks, Inbox and each List show their unfinished Tasks (Ready and In Progress), as the core counts them, whatever is searched or filtered; a List counts only its own Tasks, and a place with none shows no number. Settings chooses where they show: every folder (the default), only the open folder, or none (batch 3, Ticket 05, owner decisions Q45, Q46 and Q48). Screen readers hear "12 unfinished" after the folder's name.
- **States:** hover (and keyboard focus within a row) is sidebar hover yellow, except on disabled entries; current page is folder-selected gray, also while hovered; a row that is a drop target during drag-reorder is folder-selected gray, its action fill included. Row actions (22px icon buttons: icon and colour, new List inside, rename and remove on a List, with no new List inside on a List five levels deep; icon and colour, new subfolder, rename, move and remove on a Note Folder) appear only on row hover or keyboard focus. Lists and Note Folders start collapsed; the window remembers which ones the person opened.
- **Action overlay:** the actions sit over the end of the row on an opaque fill matching the row (hover yellow; folder-selected gray on the current row or a drop target; the sidebar colour on a disabled row), squared on the left and rounded with the row on the right. The name keeps its full width and simply runs under them; no gutter is reserved, so nothing reflows on hover and icons never overlap visible text. Quiet folders (removed-lists toggle, appearance toggle) use secondary gray for both icon and text.
- **New List:** an inline field styled as a folder row with a plus icon; its confirm action appears on focus.
- **Style:** a List or Note Folder with a Style shows its chosen Lucide icon (from a curated set of about 250) in its Style colour in place of the folder icon; either part left unset keeps the default (folder icon, accent). The first row action (palette icon) opens the picker inline under the row, on the sidebar fill with a hairline border and 8px radius; nothing floats. Top to bottom: a preview of the row, a "Colour" radio group of 24px cells, 7 to a row ("No colour", a hollow ring, then the twelve 16px swatches; the chosen one sits on folder-selected gray with a 2px primary-text ring), a field-gray "Search icons" field, an "Icon" radio group of 24px cells, 8 to a row and scrolling past six rows ("Default icon", then the icons in secondary gray or the chosen colour; a search keeps names where each typed word starts a word of the name), then small Save (primary) and Cancel buttons. Each group is one tab stop; the arrow keys move and choose across and down its grid, Home and End jump to its ends, Down in the search field enters the icons, Escape cancels. Both choices are a draft until Save writes them at once.
- **Manual order:** Lists and Note Folders move by dragging the row. Nothing lifts: the dragged row stays in place dimmed to 45% and the pointer shows a grabbing hand. A 2px accent line shows where it lands, indented to the level it would join, and the folder-selected gray on a folder means inside it. Escape cancels. Alt with the arrow keys does the same from the keyboard.

### Task Row (signature)
A Notes list cell.
- **Structure:** 18px status ring, then a bold single-line title over a gray second line ("60%" in primary text, then the Next Step or description preview), metadata right-aligned at 12px capped at 45% width.
- **Status ring:** Ready is a tertiary-gray outline; In Progress is an accent outline with a 6px accent dot; Completed is a filled accent disc with an ink check. Won't Do (a Completed Task set aside, ADR 0008) keeps the tertiary-gray outline with a cross inside, never the accent disc or the check.
- **New task notes (batch 5, owner 2026-12-09):** once a title is typed, the capture row opens the open Task's notes editor in secondary text (placeholder "Notes (optional)" in tertiary), with its Add image link. Images pasted, dropped or chosen show in the draft at once and wait in the app until Add task writes them with the Task; a refused image is a red line under the notes, and Add task is disabled while one is still on its way. ⌘↩ (Ctrl+Return) anywhere in the capture row adds the Task and Add task carries the same quiet ⌘↵ as Save; Return in the notes is a new line. A Task the core refuses keeps the whole draft, images included; an image still on its way keeps the draft open, and Add image is dimmed while the draft cannot change. Each image is kept under the id the notes already name, so a copy pasted into an open Task's notes before Add task shows there once the Task is added.
- **Check button (Ticket 16):** the row's ring is a button, before the row's title in the Tab order, with the shared focus ring (it stays round) and a hit area reaching 4px past the ring. Its name says what a click does: "Complete “Title”" on a Ready or In Progress Task, "Reopen “Title”" on a Completed one (back to the status it was completed from, Q48, with the progress it had there), "Clear Won't do for “Title”" on a Won't Do Task (back to the status it had before it was set aside). Each is the status capsule's own change. It never opens the row or starts a drag, and it is disabled (dimmed like any disabled control) while the Task has unsaved edits, or any Task's save or move is on its way. One check at a time: the second click of a double click checks nothing, nor does any check for 400 ms after one, so the row sliding under the pointer is not checked too. The arrow keys move from a check to the check of the row above or below (Home and End to the first and last), as they do between titles. Once its Task leaves for another group, focus left behind goes to the title of the row now in its place (the last row when it was last; New task when the view is empty) without scrolling, and the Task view's polite live region says "“Title” completed" or "“Title” reopened". The small ring in the status capsule stays a picture.
- **Won't Do:** in the Completed group, its title is struck through in the completed secondary gray and the metadata starts with a plain-text "Won't do · 40%" label carrying the progress it kept (no fill, no color of its own). The status capsule offers "Won't do" after Completed; it is disabled on a finished Task with the reason "Reopen it first: a finished Task can't be set aside" (title and aria-description), and Ready is offered to every Task, which keeps its progress there (ADR 0006 addendum, 2026-11-18); a Ready Task with progress shows its percentage on its second line, as an In Progress one does. The progress history names the entry "Won't do".
- **Notes with images (batch 4, ADR 0012):** an open Task's notes are the Note editor at the Task page's 14px/1.5, with no sheet margins, so headings, lists and checklists work as in Notes. An image pasted, dropped or chosen with the small accent "Add image" text button under the notes sits on its own line where the cursor was, as wide as the notes (at most 480px tall), with 8px corners; while it loads a field-gray 160×90 block holds its place. The collapsed row never shows an image or its reference.
- **Task menu: Difficulty and Move to (batch 5, owner 2026-12-09):** after Priority come a Difficulty submenu (No difficulty, then Very easy to Very hard, the current one ticked) and a Move to submenu: Inbox, then every loaded List not in Removed in sidebar order (the same places as the open Task's List control; a Task whose own List is not loaded yet shows a ticked, inert "Current List (not loaded)" first), a nested List indented 16px a level under its parent and shown by its own name (its path "Work › Reports" is read and shows on hover; a top-level List needs no tooltip), the Task's own place ticked and inert. Choosing is the open Task's Difficulty or List control's change; both are dimmed while the Task has unsaved edits. A menu sheet taller than the window scrolls inside itself (scrolling it does not close the menu or carry on to the page, and hovering an item never scrolls it), and a long name ends in "…" past 320px.
- **In several Lists (batch 4, ADR 0013):** beside the List capsule, each other List the Task is also in is a capsule "Also in <List>" (ellipsis past 260px) with a 18px round X, "Stop showing in <List>"; then an "Also show in…" capsule select offering the Lists it is not in. The Task menu has "Also show in" with a submenu of those Lists, after Priority, Difficulty and Move to. Dragging a row onto a sidebar List with Option held fills that List's row like a drop into it. In a List view, a Task the List shares offers two buttons at the foot: a neutral small "Remove from this List" and the red "Move to Removed from all Lists".
- **Subtasks (batch 4, ADR 0011):** an open Task shows its checklist under the description, headed "Subtasks" like the linked Notes: each item a 16px round check (accent disc with an ink tick when done, the done text struck through in tertiary gray) and a 13px text that grows to show long items whole. Return saves an edit (Shift+Return breaks the line), Escape drops it, Option+↑/↓ moves the item; a quiet X (red under the pointer) shows on hover or focus and removes it with an Undo line. "Add subtask" at the end adds with Return. The row's metadata shows a list-check icon and "2/5" in tabular numerals, accent once all are done, and nothing without a checklist.
- **Hide Completed (batch 4, owner decisions 2026-11-17):** every Task view (All tasks, Inbox, each List) hides its Completed Tasks, Won't Do included, until the person shows them there. Under the list, where the Completed group sits when shown, one quiet 13px accent-text row says "Show Completed (N)", N counted by the core with the view's filters; once shown it says "Hide Completed". It shows only on the last page, and also under an empty list. Each view remembers its choice in the window's storage, across restarts. A search, the Completed or Won't Do status filter, or one Task opened from a Note always shows Completed Tasks, and then the row is not offered; nor under a Ready or In Progress filter, which leaves them out anyway. A Task completed while they are hidden leaves the list at once and joins the count, unless it holds unsaved text, which stays on screen. The count shown is always the current view's: none shows until it arrives.
- **New Task mark (batch 3, Ticket 02):** a Task just added shows a pale-yellow row fill, half the sidebar hover yellow over the canvas (`color-mix` 50%; the full yellow drops red, orange and faint row text and the status ring below WCAG AA), with no border, kept under the pointer, and screen readers hear "Just added". Every new Task keeps it until 20 seconds after its row is half on screen with the window in front, then the yellow eases away over 800ms (owner decision 2026-11-17, batch 4). A Task the person adds in the window also loses it as soon as any Task is opened (the toast, a click or the keyboard); several adds in a row are all marked; switching List keeps it. A Task the CLI or an MCP client creates while Tasknotes runs (its window open, or hidden to the menu bar) gets the same mark and no toast, and loses it early only when it is itself opened. View state only: quitting (⌘Q) clears every mark, and a Task created while Tasknotes was not running gets none (owner decisions 2026-11-11, Q6–Q18).
- **Separators:** 1px hairline inset from 38px to 10px from the right, hidden next to a hovered, expanded or newly added row.
- **Selected:** the row fills with the selection color and every child, including the ring, switches to the selection text color.

### Expanded Task Page
The selected row opens a page underneath it, indented to the 38px content edge: a tertiary timestamp line, the 20px editable title, a 14px borderless description, then property capsules, the progress editor and progress history. Fields are borderless and blend into the page; Save actions appear only when there is something to save.

### Property Capsules
- **Style:** 13px-radius capsules on field gray, 12px secondary text, a 13px leading icon (status ring, priority icon, difficulty signal bars, folder, calendar, tag; No Difficulty takes a neutral dashed square, never Very easy's bars) and a bare select or input with no native chrome.
- **Focus:** the whole capsule takes the focus outline.

### Inputs / Fields
- **Capture row:** a dashed 18px ring and a bold borderless title field; the row takes hover gray when focused or open and reveals a description field and actions indented at 38px.
- **Next Step:** borderless 14px field with a 1px hairline underline that turns accent on focus.
- **Progress note:** field-gray textarea, 6px radius, vertically resizable.
- **Progress:** a 4px hairline track with an accent fill, beside a small field-gray number box.
- **Focus:** a 2px translucent-yellow outline offset by 1px on every focusable element.

### Progress History
A compact 12px timeline: tertiary date, then status and "from% -> to%" in primary text with tabular numerals, then note and "Next:" lines in secondary gray, each entry separated by a hairline.

### Notes Workspace
Apple Notes columns: the folder sidebar, a Note list, then the editor.
- **Note list:** a Headline "Notes" with the compose icon, then 7px-radius cells of a bold single-line title over a 12px tertiary date; the open Note takes the selected row color. Older Notes load from a small accent-text "Load more Notes" action under the list.
- **Editor:** a borderless sheet centered at 720px with 32px side padding (16px on a phone). Note text is a reading size above Body Page: 15px/1.55, headings 24, 19, 16 and 15px at 700. Checklist items draw an 18px circle that fills with the accent and an ink tick when done; quotes take a 3px folder-selected bar and secondary text; code is monospace on field gray (6px radius for blocks, 5px inline).
- **Title line (batch 4, owner 2026-11-18):** the first line with any text names the Note, so the editor shows it as its title: 24px at 700, like a heading, with 10px below, while the Markdown stays as written. A first line that is a list, quote or code keeps its own look.
- **Banners:** save errors use the error banner; "changed somewhere else" uses the notice banner with its two choices as small buttons.

### Settings
A page like Removed: the Headline "Settings", then Label Strong section names ("Appearance", "Keyboard") in secondary gray. Appearance is a radio group of 28px folder-style rows (Lucide icon, label) with the accent as the radio color; keyboard focus outlines the whole row. "Task counts in the sidebar" follows in the same rows without icons (Every folder, Open folder only, None) and one tertiary hint: "Each number is the Ready and In Progress Tasks in that place." Keyboard lists each shortcut as a hairline-separated row, label left and the keys right in secondary gray. Settings is a quiet folder at the bottom of the sidebar, above the appearance toggle.

"Menu bar and Quick Capture" (after Sound, before Keyboard; the heading and first checkbox name the tray as the system does: "menu bar" on a Mac, "notification area" on Windows, "system tray" elsewhere) uses the same 28px rows with checkboxes: "Keep Tasknotes in the menu bar" and "Open Quick Capture with a global shortcut", each followed by a tertiary hint saying what happens now. The hints and refusal reasons are the shell's words for this system; the New task keys come from the shared shortcut table. An unreadable settings file shows one tertiary line that the defaults are in use. Recording a shortcut is a small "Press the new shortcut" button indented under its row; the chosen combination shows as `kbd` beside "Change shortcut". A refused or taken combination is plain text: the reason in red, then secondary gray lines naming what still works ("⌘N still creates a task inside Tasknotes."). No dialogs. The one banner is in the Task view at launch, when the saved shortcut could not be registered: the ordinary notice banner with Open Settings and Dismiss, shown once.

"Backups and export" (after Menu bar and Quick Capture, before Keyboard): one tertiary line naming the policy ("the last 7 days, 4 weeks and 3 months"), then the backups as hairline-separated 32px rows — date and time left, the kind (Daily, Manual, Before a restore) in 12px secondary gray, a small "Restore…" button right — and a small "Back up now" button. Restore asks inline, no dialog: a tertiary question naming the backup's date and that a backup of the current data is kept first, with "Replace and restore" (primary, small) and "Cancel"; success reloads the window. Export is a 28px checkbox row "Include Notes marked Exclude from AI" (off by default), then "Export as JSON" and "Export as Markdown" small buttons and a tertiary line that exports go to Downloads with Removed items included and labeled; the result is a status line "Saved to …", a refusal the red error hint.

### Pomodoro
A compact block at the foot of the sidebar, above Settings, between two hairlines; nothing floats and there is no extra window. A head row: the Lucide timer icon in the accent, "Pomodoro" in Body Strong, and the time right-aligned in bold tabular numerals ("12:34" left; after the planned end the running Overtime "+07:12" in accent text; "Done" when a break is over), a timer to screen readers that is not announced. The window shows the timer's seconds as the shell sends them and counts none itself; only the Pomodoro page's day rail reads the wall clock, once a minute, to draw now. Under it one 12px secondary status line ("Focus · Task title", "Paused · Task title", "Focus done · Task title", "Break", "Break paused", "Long break", "Break over") that screen readers hear politely. Idle shows a field-gray select ("No Task" and the unfinished Tasks on the page, the open Task offered first) and a small primary "Start focus". After that only the choices the timer waits for, as small buttons: Resume (primary) while paused; at the planned end Start break (primary, Overtime not counted) and "Count +07:12" (the live Overtime, counted, and the break starts); Start focus during or after a break (for the last focus's Task); and Stop always. The one-time notification tip sits inside the block under a hairline: one secondary line naming the Persistent style, then "Open Notification Settings" and "Dismiss". A session the shell could not store shows its reason as a red line with "Try again" (primary) and "Discard" until one is chosen. Other errors are one red line.

While a session or break runs, the menu bar carries a title-only item of its own ("🍅 12:34", "🍅 +07:12", "☕ 04:59", "☕ Done", and "⏸ 12:34" while paused) with the same choices: Pause or Resume and Start break while a focus counts down, Start break and "Count +07:12" (updated in place) at its end, Pause or Resume and Start focus in a break, Stop Pomodoro and Open Tasknotes; it leaves when the timer stops. While a session waits to be stored the title starts with "⚠️" ("⚠️ Not saved" once stopped) and the menu offers "Try saving the session again" and "Discard the unsaved session". The focus end and the break end each send one notification ("Focus done" with Start break / Count overtime; "Break over" with Start focus), withdrawn once answered anywhere; a notification never offers the early Start break, so an old one cannot end a newer focus. Settings keeps a "Pomodoro" heading after Sound with one tertiary line, "Focus and break lengths and Silent notifications are on the Pomodoro page.", and a small "Open Pomodoro" button.

Pause holds a focus or a break: paused time counts as nothing and a planned end never passes while paused. Start break before the planned end ends the focus Ended Early (GLOSSARY): its minutes count as focus time and its Task's Progress Entry, but it is not a session and does not move the cycle; under a minute it is Stopped. Past the planned end, Stop stores the focus Finished without Overtime (owner decisions 2026-11-11, batch 3 Q29, Q43–Q44).

### Pomodoro Page
The page behind the quiet "Pomodoro" folder (Lucide history icon) under the sidebar block and ⌘K "Pomodoro" (batch 3, Ticket 04, layout A, chosen by the owner 2026-11-11 after three previews; "simple and little text"). Its Headline is for screen readers only; the first screen is the timer alone.
- **Timer (first screen, centred):** the Task line, a 13px secondary capsule link that opens the Task picker while idle (the chosen Task in primary weight 600, or "Focus" without one; chevron after it); the running focus's Task, or "Next: Task" in a break, as plain text otherwise. Under it a 288px ring: a 4px hairline track, a Notes yellow arc that fills clockwise from the top as the focus is spent (gray `text-3` in a break), a knob at its head; while paused the arc dims (45% into the canvas) and the knob turns hollow, with the time and "Paused" saying so (a paused break stays gray); and for Overtime a 2px accent-text second lap inside it. In the ring the time in 68px light (300) tabular numerals ("+07:12" in accent text, regular, after the planned end) over one 13px tertiary word: Ready, Focus, Paused, Overtime, Break, Long break, Break over. A paused time breathes (opacity to 60% and back, 1.6s, still 3:1 at its faintest) unless Reduce Motion is on. Four 7px cycle beads under the ring as the shell counts the cycle (the sessions before the long break; filled yellow done, a yellow ring for the focus under way, hairline to come; a long break shows them all done), which screen readers hear as "Session 3 of 4 before the long break".
- **Buttons:** one 36px pill, 148px at least, 18px radius, 14px weight 600 (Timer Button, a step above Body for the one control on the page): yellow with accent ink only while the timer waits for the person (Start, Resume, Start break at the end, Start focus once a break is over); a field-gray Pause while it runs (owner decision Q40). Beside it a 36px round Stop with a filled 12px square in secondary gray. Under it at most one quiet 12px text button: "Start break" while a focus runs or is paused, "Count +07:12" at the end, "Skip to focus" in a break.
- **Lengths:** a 16px sliders icon button at the page's top right opens a sheet (below).
- **Today's rail:** under the timer, a 640px line: "Today" in secondary, a hairline from the first session's hour (08 at the latest) to an hour past now, in two-hour steps labelled in 10px tertiary tabular numerals, one 8px mark per session at its time and length (Finished and Ended Early yellow, Stopped a hollow tertiary outline), the focus under way as a dim mark from its start (a pause never moves it) up to now, now as a 1px secondary line, and today's counted focus at its end ("1h 07m"). Each mark names its times, Task and outcome to the pointer and screen readers; the record below says the same for the keyboard.
- **Focus record:** a 560px column below: "Focus record" in Body Strong with the core's all-time totals on its baseline in 12px tertiary ("148 sessions · 61h 47m all time"), then each local day as the history counts it, newest first: its name in Body Strong ("Today", "Yesterday", "Tuesday, Nov 10", with the year when not this year's) and its count right-aligned in 12px tertiary ("2 · 1h 07m · 1 stopped", in words for screen readers). Its sessions, oldest first, are 32px rows with a hairline above: a 7px dot (yellow, or a hollow tertiary ring for Stopped; its name is the outcome: "Finished", "Break started early, 10 min counted", "Stopped after 12 min"), the times on the clock the session started on ("9:00 AM – 9:25 AM") in 12px secondary tabular numerals, the Task title as a plain button that opens the Task alone (banner "Showing the Task of a Pomodoro Session") or "No Task" / "Task removed" in tertiary, and the length right ("25 + 7m", "25m", "10m"). A Stopped row steps down to tertiary throughout. Fourteen days load at first, then "Load more days". Empty, it says "No Pomodoro sessions yet" and shows no totals. It reads again when the shell stores a session and after outside changes, keeping the days already loaded. On a phone the times move under the Task.
- **Sheets:** the Task picker (320px) and the lengths sheet (288px) take the Task menu's look under what opened them (centred under the Task line; flush right under the icon) and never leave the window. The picker: a field-gray "Search Tasks" field that keeps focus (accent underline), "No Task" with a dashed ring, then In Progress and Ready groups under 11px tertiary labels, each Task a 26px row with its small status ring, title and List name in 12px tertiary ("Inbox" without one), read and searched by the core a page at a time: In Progress to its end before Ready, the next page as the list nears its end or the highlight reaches it, and on until the chosen Task is shown. Arrows, Home and End move the selected-row highlight, which stays in view, Return chooses, Escape and Tab close and give focus back. On the sheet's sidebar gray the In Progress ring and dot take accent text, because the light ochre fill is 2.9:1 there. The lengths sheet: four 34px rows (Focus, Break, Long break in min; Long break after in sessions) with a field-gray stepper (− number +), a hairline, a Silent notifications checkbox that applies at once, and Cancel and Save (primary) only when a length changed; out-of-range values show the shell's limits as a red line and keep Save disabled.

### Command Palette (⌘K)
A 560px sheet on the sidebar gray, 72px from the top of the window, with a 1px hairline edge and 8px radius; no shadow and no dimmed backdrop. A search field (accent underline when focused) over 28px command rows: label left, its group ("Go to", "Actions") right in tertiary gray. The highlighted row takes the selected-row color. Free text adds a last row, "Search for "text"".

### Task Menu
Right-click on a Task row, or Shift+F10 / the menu key on it, opens a sheet in the app's own look rather than the system menu (owner decision 2026-11-11, batch 3 Q21): at least 200px wide, on the sidebar gray with a 1px hairline edge, 8px radius and 4px padding; no shadow and no backdrop. 26px items in 13px text with a 16px leading column for a tick or icon: Open (Close on the open Task); a hairline; Ready, In Progress, Completed, Won't do, the current one ticked and the ones the status control refuses in tertiary gray with the same reason; a hairline; Priority with a chevron, opening a second sheet of the same look beside it (to the left when there is no room); a hairline; Move to Removed in Alert Red with its trash icon. The item under the pointer or keyboard takes the selected-row colour, as the palette's highlighted row; Move to Removed highlighted turns solid Alert Red with canvas-coloured text. Each choice is the existing control's change: Completed on a Ready or In Progress Task is the round check (cue and Undo bar), Move to Removed the red button (Undo Notice). While the Task has unsaved edits or a save is on its way, every choice but Open/Close is dimmed. Arrows move over the enabled items (wrapping), Home and End jump, Return or Space chooses, Right opens Priority and Left or Escape closes it, Escape closes the menu and puts focus back, as a choice does, Tab closes it. Priority lists the levels in the open Task's Priority order and stays open for 250 ms while the pointer moves toward it across other items. A click elsewhere, scrolling, resizing, the window losing focus, any ⌘ shortcut (which then does its own work), leaving the Task view or the Task leaving the page closes it; both sheets always fit inside the window. Inside an open Task's fields the system menu (copy, paste) stays.

### Undo Notice
After anything moves to Removed, a flat bar in the window's last row (under the main column, beside the sidebar): hover-gray fill, hairline top, secondary text ""Title" moved to Removed" and a small Undo button. It stays in flow (never floats) and the bar leaves on the next navigation, but the last 10 moves to Removed stay undoable, newest first: ⌘Z outside a text field, or Undo in the ⌘K palette, takes back the newest even after moving between views.

After a check completes a Task, the same bar says "Task completed" with a small Undo for about 6 seconds, held while the pointer or keyboard focus is on it; it is announced politely like the Removed notice. Undo takes the Task back to the status and progress it had (Ready or In Progress, at its percentage), through the core and named against the revision the completion made, so a change made since is refused and said in the Task view's error banner. One bar shows at a time: the newer one takes the place of the other, and the moves to Removed stay undoable with ⌘Z, which never takes back a completion. The bar leaves on navigation, when that Task changes again, and for completions made through the status capsule it never shows. View state only; nothing is stored.

### New Task Toast
After a Task is added in this window, "Task added · Click to edit" sits at the bottom-right of the Task view, above the Undo Notice's row so the two never overlap: a flat hover-gray box with a hairline edge and 8px radius, 12px primary text with "Click to edit" in accent text. It, the brief notice above it and the Task Menu are the only things that sit over the rows, because they must never move the list; it casts no shadow and does not slide, only fades in and out (120ms). It stays 10 seconds (owner decision 2026-11-11), held while the pointer or keyboard focus is anywhere on it, never takes focus and is announced politely. A 22px X at its right end ("Dismiss", secondary gray, primary under the pointer) closes it at once, without a fade and without opening anything. Adding again replaces it, pointing at the newest Task. Clicking it scrolls the list to that Task (instantly), opens it and focuses its row; the open Task shows its usual open-row yellow, with no outline or flash over it (owner decision 2026-11-11, batch 3 Q5). A Task the current view hides opens on its own under a notice banner, "Showing the Task you just added", with "Show all tasks". View state only; nothing is stored.

### Brief Notice
A line that says why something did not happen, in the toast's box and type, stacked 6px above the New Task Toast (each has its own polite live region, so neither replaces the other). Today it answers a Task drag or Alt+Up/Down where Tasks cannot move: "Turn off filters to reorder Tasks", or "Open one List to reorder Tasks" in a view of several Lists. Nothing to click and never focused; nothing moves. It stays about 2 seconds and fades like the toast (120ms); a new try replaces it and starts over.

### Virtualized Task Rows
Only rows near the visible part of the list are in the page; spacers stand in for the rest, so scrolling, row heights and group headings look exactly as if every row were there. The space above a later status group belongs to its heading (`task-group-heading--later`) so it is measured. A closed row still holding typed text says "Unsaved edits" in italic secondary gray in its metadata.

### Task–Note Links
A quiet list, styled like the progress history: a Label Strong heading ("Notes" on the Task page, "Tasks" above an open Note), then 28px rows of a tertiary icon and a single-line title (a Task also shows its work status in tertiary text), separated by hairlines. Each row has a 22px unlink "x" in tertiary gray; hover is hover gray. "Link a Note" / "Link a Task" is an accent-text link that opens a field-gray picker (8px radius): recent Notes, or a search field over Tasks. Unlinking leaves a one-line notice, "Unlinked "Title". The Note itself is unchanged." with an accent-text Undo. Opening a linked Task shows it alone, expanded, under a notice banner with "Show all tasks".

## Do's and Don'ts

### Do:
- **Do** keep the canvas, sidebar, hover and field grays as the only surface steps, separated by 1px hairlines. The two tinted steps are mixes of a token into one of them, each checked for contrast: the active filter chip (accent into field gray) and Move to Removed under the pointer (Alert Red into the canvas).
- **Do** reserve Notes yellow for folder icons, status rings, tags, progress fill, focus, the selected row and the single primary action.
- **Do** use the darker accent-text value for any yellow text in light appearance and accent ink on any yellow fill.
- **Do** show priority and difficulty as icon plus label, deadlines as words ("Overdue", "Due today", "Due Oct 22"), tags as `#name`.
- **Do** build list hierarchy with bold titles and the three text grays at 13px, with tabular numerals for counts and percentages.
- **Do** design every new surface in both appearances, starting from dark.
- **Do** keep motion to 120ms background fades, a 120ms fade-in of an opening Task page or the new Task toast, a 240ms progress fill and the Pomodoro ring's 240ms colour change, and drop them under Reduce Motion. The slow exceptions are a paused Pomodoro time, which breathes over 1.6s (owner's layout A), and a new Task's mark, whose yellow eases away over 800ms when its 20 seconds are up (owner, 2026-11-17).

### Don't:
- **Don't** add hero sections, cards, gradients or filled badges; this is the SaaS-dashboard look the owner rejected.
- **Don't** reproduce macOS window chrome (traffic lights, title-bar vibrancy, translucent sidebars); the product must make sense on other platforms.
- **Don't** add shadows or lift; depth is tonal only.
- **Don't** introduce a second accent hue or a display typeface.
- **Don't** convey priority, deadline or status by color alone.
