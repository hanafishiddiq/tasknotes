import { describe, expect, it } from "vitest";
import {
  brightened, contrast, declared, mixed, over, parseColor, ruleDeclaring, rules, selectorsOf, tokens,
  type Color, type Theme,
} from "./test/stylesheet";

/**
 * WCAG AA contrast computed from the values in App.css, for both appearances.
 *
 * Which colour sits on which surface cannot be read from the stylesheet alone:
 * it depends on where the components put each class. So TEXT and INDICATORS
 * below say, by selector, where each one lands. The colour always comes from the
 * stylesheet, and a completeness check fails when a rule with a colour is in
 * neither table, so a new one cannot go unchecked.
 */
const THEMES: Theme[] = ["dark", "light"];
const AA_TEXT = 4.5;
const AA_LARGE = 3;
const AA_NON_TEXT = 3;

/** Where things sit: tokens used as fills, and the colour-mixes in MIXED. */
type Surface =
  | "bg" | "sidebar" | "hover" | "side-hover" | "side-selected" | "field" | "row-selected" | "accent"
  | "filter-chip" | "remove-hover" | "new-mark" | "red";

/** Surfaces App.css mixes from two tokens, by the rule whose background each is. */
const MIXED: Partial<Record<Surface, string>> = {
  "filter-chip": ".property.filter-chip--active",
  "remove-hover": ".button-remove:hover:not(:disabled)",
  "new-mark": ".task-card--new:not(.task-card--expanded) .task-row",
};

interface Placement {
  on: Surface[];
  /** For a rule that says `inherit` or `currentColor`: the token that comes through. */
  through?: string;
}

const ROW: Surface[] = ["bg", "hover"];
/** A Task row: also the new Task mark (batch 3, Ticket 02), half the sidebar hover yellow over the canvas. */
const TASK_ROW: Surface[] = ["bg", "hover", "new-mark"];
const SELECTED: Placement = { on: ["row-selected"], through: "row-selected-text" };

/** Text, by the selector that gives it its colour. 4.5:1, or 3:1 when the rule makes it large. */
const TEXT: Record<string, Placement> = {
  // Text with no colour of its own: headings, row titles, palette rows, code, the "%" sign.
  ":root": { on: ["bg", "hover", "sidebar", "field", "new-mark"] },
  // Shell and sidebar
  ".undo-bar": { on: ["hover"] },
  ".undo-bar--error": { on: ["hover"] },
  ".task-toast": { on: ["hover"] },
  ".task-toast-action": { on: ["hover"] },
  ".sidebar-heading": { on: ["sidebar"] },
  ".folder": { on: ["sidebar", "side-hover", "side-selected"] },
  ".folder-count": { on: ["sidebar", "hover"] },
  '.folder[aria-current="page"] .folder-count': { on: ["side-selected"] },
  // Batch 3, Ticket 05: a count on every row, so also under the pointer and on a drop target.
  ".folder:hover:not(:disabled) .folder-count": { on: ["side-hover"] },
  '.folder-row[data-drop-edge="into"] .folder-count': { on: ["side-selected"] },
  ".folder-row.drop-also-here .folder-count": { on: ["side-selected"] },
  ".folder--quiet": { on: ["sidebar", "side-hover", "side-selected"] },
  ".folder-form input": { on: ["sidebar", "hover"] },
  ".folder-form input::placeholder": { on: ["sidebar", "hover"] },
  ".sidebar-error": { on: ["sidebar"] },
  ".sidebar-link": { on: ["sidebar"] },
  ".sidebar-link:hover:not(:disabled)": { on: ["sidebar"] },
  ".folder-form select": { on: ["field"] },
  // The Pomodoro control at the foot of the sidebar
  ".pomodoro": { on: ["sidebar"] },
  ".pomodoro-time": { on: ["sidebar"] },
  '.pomodoro[data-phase="focus_done"] .pomodoro-time': { on: ["sidebar"] },
  ".pomodoro-status": { on: ["sidebar"] },
  ".pomodoro-start select": { on: ["field"] },
  ".pomodoro-tip p": { on: ["sidebar"] },
  ".pomodoro-error": { on: ["sidebar"] },
  // Icon and colour picker, inline in the sidebar
  ".style-picker-preview": { on: ["sidebar"] },
  ".style-search": { on: ["field"] },
  ".style-search::placeholder": { on: ["field"] },
  ".style-empty": { on: ["sidebar"] },
  // Toolbar, filters, capture
  ".toolbar-search input": { on: ["field"] },
  ".toolbar-search input::placeholder": { on: ["field"] },
  ".toolbar-sort": { on: ["bg"] },
  ".toolbar-sort:hover": { on: ["hover"] },
  ".property.filter-chip--active": { on: ["filter-chip"] },
  ".property.filter-chip--active select": { on: ["filter-chip"] },
  ".property.filter-chip--active input": { on: ["filter-chip"] },
  ".page-title span": { on: ["bg"] },
  ".capture-title": { on: ROW },
  ".capture-title::placeholder": { on: ROW },
  // A new Task's notes are the notes editor (batch 5), in the composer's quieter text.
  ".capture-description .note-content": { on: ["hover"] },
  ".capture-description .note-placeholder": { on: ["hover"] },
  ".capture-actions": { on: ["hover"] },
  // Buttons and banners
  ".button": { on: ["bg", "hover"] },
  ".button:hover:not(:disabled)": { on: ["hover"] },
  // Move to Removed on an open Task (batch 3, Ticket 01): Alert Red on the canvas, and on its faint red hover.
  ".button-remove": { on: ["bg"] },
  ".button-remove:hover:not(:disabled)": { on: ["remove-hover"] },
  ".button-primary": { on: ["accent"] },
  ".button-primary:hover:not(:disabled)": { on: ["accent"] },
  ".error-banner": { on: ["hover"] },
  ".notice-banner": { on: ["hover"] },
  ".loading-state": { on: ["bg"] },
  ".empty-state": { on: ["bg"] },
  ".empty-state h2": { on: ["bg"] },
  // Settings
  ".settings-heading": { on: ["bg"] },
  ".settings-choice": { on: ROW },
  ".settings-hint": { on: ["bg"] },
  ".settings-sound-row": { on: ROW },
  ".settings-sound-row[data-muted] label": { on: ROW },
  ".settings-sound-row[data-muted] output": { on: ROW },
  ".settings-sound-row output": { on: ROW },
  ".settings-shortcut dt": { on: ["bg"] },
  ".settings-backup": { on: ["bg"] },
  ".settings-backup-kind": { on: ["bg"] },
  ".settings-hint--error": { on: ["bg"] },
  ".settings-hint--error p:first-child": { on: ["bg"] },
  "kbd": { on: ["bg"] },
  // Palette
  ".palette-field input": { on: ["sidebar"] },
  '.palette-option[aria-selected="true"]': { on: ["row-selected"] },
  ".palette-group": { on: ["sidebar"] },
  '.palette-option[aria-selected="true"] .palette-group': SELECTED,
  // The Task menu (batch 3, Ticket 03): a sheet on the sidebar gray, like the palette.
  ".task-menu-item:focus": { on: ["row-selected"] },
  ".task-menu-item--remove": { on: ["sidebar"] },
  ".task-menu-item--remove:focus": { on: ["red"] },
  ".palette-empty": { on: ["sidebar"] },
  // Removed and approvals
  ".removed-hint": { on: ["bg"] },
  ".removed-item": { on: ["bg"] },
  ".removed-item-title": { on: ["bg"] },
  ".removed-item-meta": { on: ["bg"] },
  ".removed-item-blocked": { on: ["bg"] },
  ".approval-title": { on: ["bg"] },
  ".approval-meta": { on: ["bg"] },
  ".approval-stale": { on: ["bg"] },
  // The Pomodoro page (batch 3, Ticket 04): the timer, today's rail and the focus record.
  ".pomo-task": { on: ["bg", "hover"] },
  "button.pomo-task:hover": { on: ["hover"] },
  'button.pomo-task[aria-expanded="true"]': { on: ["hover"] },
  ".pomo-task--set": { on: ["bg", "hover"] },
  ".pomo-clock": { on: ["bg"] },
  '.pomo-page[data-phase="focus_done"] .pomo-clock': { on: ["bg"] },
  '.pomo-page[data-phase="break_done"] .pomo-clock': { on: ["bg"] },
  ".pomo-word": { on: ["bg"] },
  '.pomo-page[data-phase="focus_done"] .pomo-word': { on: ["bg"] },
  ".pomo-pill": { on: ["field", "hover"] },
  ".pomo-pill--go": { on: ["accent"] },
  ".pomo-second-button": { on: ["bg", "hover"] },
  ".pomo-second-button:hover": { on: ["hover"] },
  ".pomo-error": { on: ["bg"] },
  ".pomo-rail-label": { on: ["bg"] },
  ".pomo-rail-total": { on: ["bg"] },
  ".pomo-rail-hours": { on: ["bg"] },
  ".pomo-record-head h2": { on: ["bg"] },
  ".pomo-record-all": { on: ["bg"] },
  ".pomo-day-head h3": { on: ["bg"] },
  ".pomo-day-total": { on: ["bg"] },
  ".pomo-session": { on: ["bg"] },
  ".pomo-task-link": { on: ["bg"] },
  ".pomo-no-task": { on: ["bg"] },
  '.pomo-session[data-outcome="stopped"]': { on: ["bg"] },
  '.pomo-session[data-outcome="stopped"] .pomo-task-link': { on: ["bg"] },
  // Its two sheets, on the Task menu's sidebar gray.
  ".pomo-picker-search input": { on: ["field"] },
  ".pomo-picker-search input::placeholder": { on: ["field"] },
  ".pomo-picker-head": { on: ["sidebar"] },
  ".pomo-option": { on: ["sidebar"] },
  '.pomo-option[data-active="true"]': { on: ["row-selected"] },
  ".pomo-option-list": { on: ["sidebar"] },
  '.pomo-option[data-active="true"] .pomo-option-list': { on: ["row-selected"] },
  ".pomo-picker-note": { on: ["sidebar"] },
  ".pomo-picker-error": { on: ["sidebar"] },
  ".pomo-lengths-error": { on: ["sidebar"] },
  ".pomo-length": { on: ["sidebar"] },
  ".pomo-stepper input": { on: ["field"] },
  ".pomo-length-unit": { on: ["sidebar"] },
  ".pomo-silent": { on: ["sidebar", "hover"] },
  // Task rows
  ".task-group-heading span": { on: ["bg"] },
  ".note-hit": { on: ROW },
  ".note-hits-empty": { on: ["bg"] },
  ".task-card--expanded .task-row": { on: ["row-selected"] },
  ".task-card--completed .task-row-title": { on: TASK_ROW },
  ".task-row-subtitle": { on: TASK_ROW },
  ".progress-readout": { on: TASK_ROW },
  ".task-row-meta": { on: TASK_ROW },
  ".priority-pill--high": { on: TASK_ROW },
  ".priority-pill--very_high": { on: TASK_ROW },
  ".deadline-pill--overdue": { on: TASK_ROW },
  ".deadline-pill--today": { on: TASK_ROW },
  ".unsaved-marker": { on: TASK_ROW },
  ".tag-pill": { on: TASK_ROW },
  ".tag-pill--more": { on: TASK_ROW },
  ".task-card--expanded .task-row-title": SELECTED,
  ".task-card--expanded .task-row-subtitle": SELECTED,
  ".task-card--expanded .progress-readout": SELECTED,
  ".task-card--expanded .task-row-meta": SELECTED,
  ".task-card--expanded .task-row-meta > span": SELECTED,
  // The Task page
  ".task-stamp": { on: ["bg"] },
  ".task-page-title": { on: ["bg"] },
  ".task-page-body": { on: ["bg"] },
  ".task-page-body::placeholder": { on: ["bg"] },
  ".next-step-input::placeholder": { on: ["bg"] },
  ".progress-note-input::placeholder": { on: ["field"] },
  ".property input::placeholder": { on: ["field"] },
  ".property": { on: ["field"] },
  ".property-date-empty-label": { on: ["field"] },
  ".property select": { on: ["field"] },
  ".property input": { on: ["field"] },
  ".field-label": { on: ["bg"] },
  ".progress-number input": { on: ["field"] },
  ".next-step-input": { on: ["bg"] },
  ".progress-note-input": { on: ["field"] },
  ".metadata-hint": { on: ["bg"] },
  ".progress-history-heading": { on: ["bg"] },
  ".history-hint": { on: ["bg"] },
  ".history-hint button": { on: ["bg"] },
  ".history-load-more": { on: ["bg"] },
  ".history-entry-summary": { on: ["bg"] },
  ".history-entry-date": { on: ["bg"] },
  ".history-entry-note": { on: ["bg"] },
  ".history-entry-next": { on: ["bg"] },
  ".history-error": { on: ["bg"] },
  // Links between Tasks and Notes
  ".linked-heading": { on: ["bg"] },
  ".linked-open": { on: ["bg", "hover", "field"] },
  ".linked-status": { on: ["bg", "hover", "field"] },
  ".linked-add": { on: ["bg"] },
  ".linked-picker-actions .text-link": { on: ["field"] },
  ".linked-undo .text-link": { on: ["bg"] },
  ".linked-undo": { on: ["bg"] },
  ".linked-search": { on: ["bg"] },
  ".linked-empty": { on: ["field"] },
  ".linked-section .inline-error": { on: ["bg"] },
  // A Task's checklist (batch 4)
  ".subtask-text": { on: ["bg"] },
  ".subtask--done .subtask-text": { on: ["bg"] },
  ".subtask-add": { on: ["bg"] },
  ".subtask-add::placeholder": { on: ["bg"] },
  ".subtasks-error": { on: ["bg"] },
  // Images in a Task's notes (batch 4)
  ".task-image-missing": { on: ["field"] },
  ".note-add-image": { on: ["bg"] },
  ".note-image-error": { on: ["bg"] },
  ".subtask-count--all": { on: TASK_ROW },
  // Notes
  ".note-list-item": { on: ROW },
  '.note-list-item[aria-current="true"]': { on: ["row-selected"] },
  ".note-list-more": { on: ["bg"] },
  // Hide Completed's row under the Task list, at rest and under the pointer.
  ".completed-toggle": { on: ["bg", "hover"] },
  ".note-list-date": { on: ROW },
  '.note-list-item[aria-current="true"] .note-list-date': SELECTED,
  ".note-folder-picker": { on: ["field"] },
  ".note-folder-picker select": { on: ["field"] },
  ".note-save-state": { on: ["bg"] },
  ".note-search input": { on: ["field"] },
  ".note-list-empty": { on: ["bg"] },
  ".note-list-snippet": { on: ROW },
  ".note-list-snippet mark": { on: ROW },
  '.note-list-item[aria-current="true"] .note-list-snippet': SELECTED,
  '.note-list-item[aria-current="true"] .note-list-snippet mark': SELECTED,
  ".note-list-heading": { on: ["bg"] },
  ".note-content": { on: ["bg"] },
  ".note-placeholder": { on: ["bg"] },
  ".note-link": { on: ["bg"] },
  ".note-quote": { on: ["bg"] },
  ".note-check--done": { on: ["bg"] },
};

/** Marks that carry meaning without words: 3:1. Each is one rule's property. */
const INDICATORS: { selector: string; property: string; means: string; place: Placement }[] = [
  { selector: ":focus-visible", property: "outline", means: "focus ring", place: { on: ["bg", "sidebar", "hover", "side-hover", "side-selected", "field", "row-selected"] } },
  { selector: ".palette-field:focus-within", property: "border-bottom-color", means: "focus underline", place: { on: ["sidebar"] } },
  { selector: ".next-step-input:focus", property: "border-bottom-color", means: "focus underline", place: { on: ["bg"] } },
  { selector: ".task-check", property: "border", means: "Ready ring", place: { on: ["bg", "hover", "field", "new-mark"] } },
  { selector: ".task-check--in_progress", property: "border-color", means: "In Progress ring", place: { on: ["bg", "hover", "field", "new-mark"] } },
  { selector: ".task-check--in_progress::after", property: "background", means: "In Progress dot", place: { on: ["bg", "hover", "field", "new-mark"] } },
  { selector: ".task-check--completed", property: "background", means: "Completed disc", place: { on: ["bg", "hover", "field", "new-mark"] } },
  { selector: ".task-check--completed", property: "color", means: "Completed tick", place: { on: ["accent"] } },
  { selector: ".task-card--expanded .task-row .task-check", property: "border-color", means: "ring on the open row", place: SELECTED },
  { selector: ".task-card--expanded .task-row .task-check--in_progress::after", property: "background", means: "dot on the open row", place: SELECTED },
  { selector: ".task-card--expanded .task-row .task-check--completed", property: "background", means: "disc on the open row", place: { on: ["row-selected"] } },
  { selector: ".capture-ring", property: "border", means: "New task ring", place: { on: ["bg", "hover"] } },
  { selector: ".note-check::before", property: "border", means: "open checklist circle", place: { on: ["bg"] } },
  { selector: ".note-check--done::before", property: "background", means: "done checklist circle", place: { on: ["bg"] } },
  { selector: ".note-check--done::after", property: "border", means: "checklist tick", place: { on: ["accent"] } },
  { selector: ".settings-choice input", property: "accent-color", means: "checked radio or checkbox", place: { on: ["bg", "hover"] } },
  { selector: ".settings-sound-row input", property: "accent-color", means: "volume slider fill", place: { on: ["bg", "hover"] } },
  // Icon-only controls, where the glyph is all there is to see.
  { selector: ".icon-button", property: "color", means: "icon-only button", place: { on: ["bg"] } },
  { selector: ".icon-button:hover:not(:disabled)", property: "color", means: "icon-only button", place: { on: ["hover"] } },
  { selector: '.note-toolbar .icon-button[aria-pressed="true"]', property: "color", means: "pressed icon button", place: { on: ["bg"] } },
  { selector: ".folder-action", property: "color", means: "row icon button", place: { on: ["sidebar", "side-hover", "side-selected"] } },
  { selector: ".folder-action:hover:not(:disabled)", property: "color", means: "row icon button", place: { on: ["hover", "side-hover", "side-selected"] } },
  { selector: ".style-icons button svg", property: "color", means: "icon choice", place: { on: ["sidebar", "side-hover", "side-selected"] } },
  { selector: '.style-swatches button[aria-checked="true"] .style-swatch', property: "outline", means: "chosen colour ring", place: { on: ["side-selected"] } },
  { selector: ".style-swatch--none", property: "border", means: "No colour swatch", place: { on: ["sidebar", "side-hover", "side-selected"] } },
  { selector: ".folder-disclosure", property: "color", means: "folder disclosure arrow", place: { on: ["sidebar"] } },
  { selector: "button.folder-disclosure:hover:not(:disabled)", property: "color", means: "folder disclosure arrow", place: { on: ["sidebar"] } },
  { selector: ".linked-unlink", property: "color", means: "unlink button", place: { on: ["bg", "hover"] } },
  { selector: ".also-in-remove", property: "color", means: "stop showing in a List", place: { on: ["field"] } },
  { selector: ".also-in-remove:hover:not(:disabled)", property: "color", means: "stop showing in a List", place: { on: ["hover"] } },
  { selector: ".subtask-remove", property: "color", means: "remove subtask button", place: { on: ["bg", "hover"] } },
  { selector: ".subtask-remove:hover:not(:disabled)", property: "color", means: "remove subtask button", place: { on: ["hover"] } },
  { selector: ".subtask-check", property: "border", means: "open subtask circle", place: { on: ["bg"] } },
  { selector: ".subtask-check:checked", property: "border-color", means: "done subtask circle", place: { on: ["bg"] } },
  { selector: ".subtask-check:checked::after", property: "border", means: "subtask tick", place: { on: ["accent"] } },
  { selector: ".settings-mute", property: "color", means: "mute button", place: { on: ["bg", "hover"] } },
  // The new Task toast's X (batch 3, Ticket 02), on the toast's hover-gray box.
  { selector: ".task-toast-close", property: "color", means: "toast dismiss button", place: { on: ["hover"] } },
  { selector: ".task-toast-close:hover", property: "color", means: "toast dismiss button", place: { on: ["hover"] } },
  // The Pomodoro page (batch 3, Ticket 04): what the ring, the beads and the rail say without words.
  { selector: ".pomo-ring-arc", property: "stroke", means: "spent focus", place: { on: ["bg"] } },
  { selector: '.pomo-page[data-phase="break"] .pomo-ring-arc', property: "stroke", means: "spent break", place: { on: ["bg"] } },
  { selector: ".pomo-ring-lap", property: "stroke", means: "Overtime lap", place: { on: ["bg"] } },
  { selector: '.pomo-page[data-phase="break_done"] .pomo-ring-arc', property: "stroke", means: "a break spent", place: { on: ["bg"] } },
  { selector: ".pomo-ring-knob", property: "fill", means: "where the time is", place: { on: ["bg"] } },
  { selector: '.pomo-page[data-phase="break"] .pomo-ring-knob', property: "fill", means: "where the break is", place: { on: ["bg"] } },
  { selector: '.pomo-page[data-phase="break"][data-paused] .pomo-ring-knob', property: "stroke", means: "a paused break's knob", place: { on: ["bg"] } },
  { selector: '.pomo-bead[data-state="done"]', property: "background", means: "finished in the cycle", place: { on: ["bg"] } },
  { selector: '.pomo-bead[data-state="now"]', property: "box-shadow", means: "the focus under way in the cycle", place: { on: ["bg"] } },
  { selector: ".pomo-mark", property: "background", means: "a counted session today", place: { on: ["bg"] } },
  { selector: '.pomo-mark[data-outcome="stopped"]', property: "box-shadow", means: "a Stopped session today", place: { on: ["bg"] } },
  { selector: ".pomo-rail-now", property: "border-left", means: "now on today's rail", place: { on: ["bg"] } },
  { selector: ".pomo-dot", property: "background", means: "a counted session", place: { on: ["bg"] } },
  { selector: '.pomo-session[data-outcome="stopped"] .pomo-dot', property: "box-shadow", means: "a Stopped session", place: { on: ["bg"] } },
  { selector: ".pomo-picker-search:focus-within", property: "box-shadow", means: "focus underline", place: { on: ["field"] } },
  { selector: ".pomo-stop", property: "color", means: "Stop button", place: { on: ["bg"] } },
  { selector: ".pomo-stop:hover", property: "color", means: "Stop button", place: { on: ["hover"] } },
  { selector: ".pomo-stepper button", property: "color", means: "length step button", place: { on: ["field"] } },
  { selector: ".pomo-stepper button:hover:not(:disabled)", property: "color", means: "length step button", place: { on: ["hover"] } },
  { selector: ".pomo-silent input", property: "accent-color", means: "checked Silent", place: { on: ["sidebar", "hover"] } },
  { selector: ".pomo-option-ring", property: "border", means: "Ready ring", place: { on: ["sidebar"] } },
  { selector: ".pomo-option-ring--in_progress", property: "border-color", means: "In Progress ring", place: { on: ["sidebar"] } },
  { selector: ".pomo-option-ring--in_progress::after", property: "background", means: "In Progress dot", place: { on: ["sidebar"] } },
  { selector: '.pomo-option[data-active="true"] .pomo-option-ring', property: "border-color", means: "ring on the highlighted Task", place: { on: ["row-selected"] } },
  { selector: '.pomo-option[data-active="true"] .pomo-option-ring--in_progress::after', property: "background", means: "dot on the highlighted Task", place: { on: ["row-selected"] } },
];

/** Rules with a colour that deliberately need no pair here, each with why. */
const NO_PAIR_NEEDED: Record<string, string> = {
  "::selection": "checked on the highlight below, as what every selected text takes",
  "button": "says inherit: what comes through is checked at its source",
  "input": "says inherit: what comes through is checked at its source",
  "textarea": "says inherit: what comes through is checked at its source",
  "select": "says inherit: what comes through is checked at its source",
  ".toolbar-sort select": "says inherit: checked as .toolbar-sort",
  ".save-shortcut": "says inherit: checked as the Save button it sits in",
  ".button-primary:disabled": "disabled controls are exempt from WCAG contrast",
  '.task-menu-item[aria-disabled="true"]': "disabled controls are exempt from WCAG contrast",
  ".folder-row--removed": "no component uses this class any more",
  // Decorative icons beside a text label that says the same thing.
  ".folder svg": "decorative icon beside its name",
  ".folder--quiet svg": "decorative icon beside its name",
  ".folder-form svg": "decorative icon beside its field",
  ".folder-form--new svg": "decorative icon beside its field",
  ".folder-form--nested svg": "decorative icon beside its field",
  ".style-picker-preview svg": "decorative preview beside its name; each chosen colour is checked in style-picker.test",
  ".settings-choice svg": "decorative icon beside its label",
  ".pomodoro-head svg": "decorative icon beside its name",
  ".note-hit svg": "decorative icon beside its title",
  ".linked-open svg": "decorative icon beside its title",
  ".note-folder-picker svg": "decorative icon beside its select",
  ".toolbar-search": "the colour reaches only a decorative icon; the field sets its own",
  ".palette-field": "the colour reaches only a decorative icon; the field sets its own",
  ".palette-field:focus-within": "the colour reaches only a decorative icon; the underline is checked",
  ".note-search": "the colour reaches only a decorative icon; the field sets its own",
  ".pomo-picker-search": "the colour reaches only a decorative icon; the field sets its own",
  ".task-card--expanded .task-row .task-check--completed": "this colour is the disc's; the disc is checked",
  ".task-card--expanded .task-row .task-check--completed svg": "the tick sits on the disc; the disc is checked",
};

/**
 * Marks dimmed on purpose (the owner's layout A) that repeat what words beside
 * them say, so WCAG 1.4.11 asks no 3:1 of them; each with the words that say it.
 */
const SAID_IN_WORDS: Record<string, string> = {
  ".pomo-page[data-paused] .pomo-ring-arc": "a paused focus: the time and \"Paused\" under it",
  ".pomo-page[data-paused] .pomo-ring-knob": "a paused focus: the time and \"Paused\" under it",
  ".pomo-mark--now": "the focus under way: the ring and time above, and the mark's own name",
};

/** Lines and fills that separate or decorate and say nothing by themselves. */
const DECORATIVE_LINES = [
  ".undo-bar", ".task-toast", ".sidebar", ".toolbar", ".settings-shortcut", ".settings-backup", ".palette", ".palette-field",
  ".removed-item", ".pomo-session", ".pomo-rail-line::before", ".pomo-ring-track", ".approval",
  // A hover outline beside a hover fill, which is what shows the pointer.
  ".progress-number:hover", ".pomo-pill:hover", ".task-menu", ".task-slot + .task-slot .task-card::before", ".history-entry", ".linked-item",
  ".note-list-pane", ".next-step-input", ".note-quote", ".style-picker", ".pomodoro", ".pomodoro-tip",
  // The sidebar's resize edge lights up under the pointer; its separator role and focus ring carry the meaning.
  ".sidebar-resizer:hover::after", "body.sidebar-resizing .sidebar-resizer::after",
];

/** These repeat the ring on a wrapper, so they are the same colour on the same surfaces. */
const OUTLINED_LIKE_THE_RING = [
  ".toolbar-search:focus-within", ".toolbar-sort:focus-within", ".settings-choice:has(input:focus-visible)",
  ".settings-mute:focus-visible", ".settings-sound-row input:focus-visible", ".property:focus-within",
  ".progress-number:focus-within", ".progress-note-input:focus-visible", ".note-search:focus-within",
  ".pomodoro-start select:focus-visible",
  ".subtask-check:focus-visible", ".subtask-text:focus-visible", ".subtask-add:focus-visible",
];

/** Text colours as selected text, against the highlight over what they are written on. */
const SELECTED_TEXT: Record<string, Surface[]> = {
  ":root": ["bg", "hover", "field", "sidebar"],
  ".note-quote": ["bg"],
  ".note-link": ["bg"],
  ".note-check--done": ["bg"],
  ".capture-description .note-content": ["hover"],
};

interface Pair { id: string; foreground: Color; surface: Color; need: number }

function palette(theme: Theme) {
  const values = tokens(theme);
  const color = (name: string): Color => parseColor(values[name]);
  const mix = (selector: string): Color => {
    const found = /color-mix\(in srgb, var\(--([\w-]+)\) (\d+)%, var\(--([\w-]+)\)\)/.exec(
      declared(ruleDeclaring(selector, "background")!, "background")!,
    )!;
    return mixed(color(found[1]), Number(found[2]), color(found[3]));
  };
  const surface = (name: Surface): Color => {
    const from = MIXED[name];
    return from ? mix(from) : color(name);
  };
  /** The one var() or currentColor in a declaration's value, as a colour. */
  const resolve = (value: string, place: Placement, own: string | null): Color => {
    const named = /var\(--([\w-]+)\)/.exec(value);
    if (named) return color(named[1]);
    if (/currentColor|inherit/i.test(value)) {
      if (own && !/currentColor|inherit/i.test(own)) return resolve(own, place, null);
      if (place.through) return color(place.through);
    }
    throw new Error(`Cannot tell what colour "${value}" is here`);
  };
  return { color, surface, resolve };
}

/** A translucent colour or element as it really shows, then its contrast there. */
function shown(foreground: Color, surface: Color, opacity: number): [Color, Color] {
  return [over({ ...foreground, a: foreground.a * opacity }, surface), surface];
}

function textPairs(theme: Theme): Pair[] {
  const { surface, resolve } = palette(theme);
  return Object.entries(TEXT).flatMap(([selector, place]) => {
    const rule = ruleDeclaring(selector, "color");
    if (!rule) throw new Error(`No colour in App.css for ${selector}`);
    const size = Number(/([\d.]+)px/.exec(declared(rule, "font-size") ?? "")?.[1] ?? 0);
    const bold = Number(declared(rule, "font-weight") ?? 400) >= 700;
    const large = size >= 24 || (size >= 18.66 && bold);
    const opacity = Number(declared(rule, "opacity") ?? 1);
    const lift = /brightness\(([\d.]+)\)/.exec(declared(rule, "filter") ?? "")?.[1];
    return place.on.map((name): Pair => {
      let [foreground, under] = shown(resolve(declared(rule, "color")!, place, null), surface(name), opacity);
      if (lift) [foreground, under] = [brightened(foreground, Number(lift)), brightened(under, Number(lift))];
      return { id: `${theme} text ${selector} on ${name}`, foreground, surface: under, need: large ? AA_LARGE : AA_TEXT };
    });
  });
}

function indicatorPairs(theme: Theme): Pair[] {
  const { surface, resolve } = palette(theme);
  return INDICATORS.flatMap(({ selector, property, means, place }) => {
    const rule = ruleDeclaring(selector, property);
    if (!rule) throw new Error(`No ${property} in App.css for ${selector}`);
    return place.on.map((name): Pair => {
      const [foreground, under] = shown(resolve(declared(rule, property)!, place, declared(rule, "color")), surface(name), 1);
      return { id: `${theme} indicator ${means} (${selector} ${property}) on ${name}`, foreground, surface: under, need: AA_NON_TEXT };
    });
  });
}

function selectionPairs(theme: Theme): Pair[] {
  const { color, surface, resolve } = palette(theme);
  return Object.entries(SELECTED_TEXT).flatMap(([selector, on]) => on.map((name): Pair => {
    const highlight = over(color("selection"), surface(name));
    // Highlighted text takes the ::selection colour, whatever its own colour is.
    const foreground = resolve(declared(ruleDeclaring("::selection", "color")!, "color")!, { on }, null);
    return { id: `${theme} selected text ${selector} on the highlight over ${name}`, foreground, surface: highlight, need: AA_TEXT };
  }));
}

const allPairs = (theme: Theme) =>
  [...textPairs(theme), ...indicatorPairs(theme), ...selectionPairs(theme)];

const ratio = (pair: Pair) => contrast(pair.foreground, pair.surface);

describe.each(THEMES)("WCAG AA contrast from App.css, %s appearance", (theme) => {
  for (const pair of allPairs(theme)) {
    it(pair.id, () => {
      expect(ratio(pair), pair.id).toBeGreaterThanOrEqual(pair.need);
    });
  }
});

describe("the contrast check itself", () => {
  it("computes the published reference values", () => {
    const [black, white] = [parseColor("#000000"), parseColor("#ffffff")];
    expect(contrast(black, white)).toBeCloseTo(21, 5);
    // #777777 on white is the textbook near-miss.
    expect(contrast(parseColor("#777777"), white)).toBeCloseTo(4.48, 2);
    expect(over(parseColor("rgba(0, 0, 0, 0.5)"), white)).toEqual({ r: 127.5, g: 127.5, b: 127.5, a: 1 });
  });

  it("knows every rule that sets a text colour", () => {
    const hasColor = rules.filter((rule) => rule.media === null && declared(rule, "color"))
      .flatMap((rule) => selectorsOf(rule))
      .filter((selector) => selector !== "from");
    const placed = new Set([
      ...Object.keys(TEXT), ...Object.keys(NO_PAIR_NEEDED),
      ...INDICATORS.filter((item) => item.property === "color").map((item) => item.selector),
    ]);
    expect(hasColor.filter((selector) => !placed.has(selector))).toEqual([]);
  });

  it("knows every rule that draws a line or a filled mark in a token colour", () => {
    const inColor = rules.filter((rule) => rule.media === null && ["border", "border-top", "border-right", "border-bottom", "border-left", "border-color", "border-bottom-color", "outline", "accent-color", "stroke", "fill", "box-shadow"]
      .some((property) => /var\(--|currentColor/.test(declared(rule, property) ?? "")))
      .flatMap((rule) => selectorsOf(rule));
    const placed = new Set([
      ...DECORATIVE_LINES, ...INDICATORS.map((item) => item.selector), ...OUTLINED_LIKE_THE_RING, ...Object.keys(SAID_IN_WORDS),
    ]);
    expect(inColor.filter((selector) => !placed.has(selector))).toEqual([]);
  });

  it("knows every rule that dims something with opacity", () => {
    // A dimmed mark or text is measured as it shows, or is here with why it needs no measure.
    const dimmedOnPurpose = new Set([
      ...Object.keys(SAID_IN_WORDS),
      // Disabled controls are exempt from WCAG contrast.
      "button:disabled", "input:disabled", "select:disabled", "textarea:disabled",
      ".folder-row[data-dragging]", ".task-slot[data-dragging]", // what is being dragged: its drop place shows where
    ]);
    const measured = new Set(Object.keys(TEXT));
    const dimmed = rules.filter((rule) => rule.media === null && /^0?\.\d+$/.test(declared(rule, "opacity") ?? ""))
      .flatMap((rule) => selectorsOf(rule));
    expect(dimmed.filter((selector) => !dimmedOnPurpose.has(selector) && !measured.has(selector))).toEqual([]);
    expect(Object.keys(SAID_IN_WORDS).filter((selector) => !rules.some((rule) => selectorsOf(rule).includes(selector))))
      .toEqual([]);
  });

  it("lets the paused time breathe no dimmer than large text allows", () => {
    // The 68px time fades and returns while paused; at its faintest it still reads at 3:1.
    const faintest = Number(declared(rules.find((rule) => rule.media === "@keyframes pomo-rest" && rule.selector === "to")!, "opacity"));
    for (const theme of THEMES) {
      const { color, resolve } = palette(theme);
      const time = resolve(declared(ruleDeclaring(".pomo-clock", "color")!, "color")!, { on: ["bg"] }, null);
      const [foreground, under] = shown(time, color("bg"), faintest);
      expect(contrast(foreground, under), theme).toBeGreaterThanOrEqual(AA_LARGE);
    }
  });

  it("uses no fill it does not check text against", () => {
    const tokensAsFills = new Set(rules.filter((rule) => rule.media === null)
      .flatMap((rule) => [...(declared(rule, "background") ?? "").matchAll(/^var\(--([\w-]+)\)$/g)].map((match) => match[1])));
    // accent-text fills only the In Progress dot in the Pomodoro Task picker: a mark with no text on it.
    expect([...tokensAsFills].sort()).toEqual(["accent", "accent-text", "bg", "field", "hover", "red", "row-selected", "row-selected-text", "selection", "sep", "side-hover", "side-selected", "sidebar"]);
  });

  it("checks text on every fill mixed from two tokens", () => {
    // A new colour-mix fill must become a MIXED surface, so the text on it is paired above.
    // A rule may give one fill to several selectors (a resting row and its hover): one of them is measured.
    const mixedRules = rules.filter((rule) => /color-mix\(/.test(declared(rule, "background") ?? ""));
    const measured = new Set(Object.values(MIXED));
    expect(mixedRules.filter((rule) => !selectorsOf(rule).some((selector) => measured.has(selector)))
      .map((rule) => rule.selector)).toEqual([]);
    expect([...measured].filter((selector) => !mixedRules.some((rule) => selectorsOf(rule).includes(selector))))
      .toEqual([]);
  });

});

/** The stylesheet does not decide these, so only the owner's on-screen check can. */
describe("contrast the stylesheet cannot settle", () => {
  it.todo("placeholders in the palette, Notes search and link search: no ::placeholder rule, so WebKit's default colour shows");
  it.todo("unchecked checkbox and radio frames and the slider track: WebKit draws them; accent-color only sets the checked fill");
  it.todo("select menus and the date picker's popover: the system draws them");
  it.todo("the Next Step and Note carets: caret-color is set for Notes only, and a caret blinks");
});
