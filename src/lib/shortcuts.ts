import { transport } from "./transport";

/** What an app-wide ⌘ shortcut does; App supplies one handler per action. */
export type ShortcutAction = "palette" | "newTask" | "search" | "settings" | "undo";

export interface Shortcut {
  /** As Settings shows it. */
  keys: string;
  label: string;
  /** For a ⌘ shortcut handled app-wide: the key pressed with ⌘ and what it does. */
  command?: {
    key: string;
    action: ShortcutAction;
    /** Inside a text field the key belongs to the field (⌘Z undoes typing). */
    outsideFields?: boolean;
    /** Pressed with ⌥ (Alt) instead of ⌘. */
    alt?: boolean;
  };
}

const { website } = transport.capabilities;
/** The website's reader may have a keyboard without ⌘: there Ctrl does its work, and the keys are named so. */
const apple = !website || /Mac|iPhone|iPad/.test(navigator.userAgent);

/** `⌘K` as this keyboard names it: "Ctrl+K" where there is no ⌘. */
const named = (keys: string) => apple ? keys
  : keys.replace(/⌘/g, "Ctrl+").replace(/⌥/g, "Alt+").replace(/↵|Return/g, "Enter");

/** The save shortcut as shown on a button, for `aria-keyshortcuts`, and as it is said. */
export const saveKeys = named("⌘↵");
export const saveKeysAria = apple ? "Meta+Enter" : "Control+Enter";
export const saveKeysSpoken = apple ? "Command Return" : "Control Enter";

/** The keyboard shortcuts: Settings lists them, useShortcuts handles the ⌘ ones. */
export const SHORTCUTS: Shortcut[] = ([
  { keys: "⌘K", label: "Command palette", command: { key: "k", action: "palette" } },
  // A browser keeps ⌘N for its own new window, and a page never hears it.
  website
    ? { keys: "⌥N", label: "New task", command: { key: "n", action: "newTask", alt: true, outsideFields: true } }
    : { keys: "⌘N", label: "New task", command: { key: "n", action: "newTask" } },
  { keys: "⌘F", label: "Search tasks and notes", command: { key: "f", action: "search" } },
  {
    keys: "⌘Z", label: "Undo the latest move to Removed",
    command: { key: "z", action: "undo", outsideFields: true },
  },
  { keys: "⌘,", label: "Settings", command: { key: ",", action: "settings" } },
  { keys: "↑ ↓", label: "Move between tasks" },
  { keys: "Return", label: "Open or close the task" },
  { keys: "Esc", label: "Close the open task" },
  { keys: "⌘↵", label: "Save the open Task edit" },
  { keys: "⌥↑ ⌥↓", label: "Move the focused List or Folder up or down" },
  { keys: "⌥← ⌥→", label: "Move the focused Folder out of its parent, or into the Folder above" },
] satisfies Shortcut[]).map((shortcut: Shortcut) => ({ ...shortcut, keys: named(shortcut.keys) }));

/** ⌘↵, with Ctrl+Return as a quiet alias: save (or add) the edit group the key was pressed in. */
export function isSaveShortcut(event: {
  key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean;
  nativeEvent: { isComposing: boolean };
}): boolean {
  return event.key === "Enter" && (event.metaKey || event.ctrlKey) && !event.altKey &&
    !event.shiftKey && !event.nativeEvent.isComposing;
}

/** How Settings and notices name the New task shortcut. */
export const newTaskKeys = SHORTCUTS.find((shortcut) => shortcut.command?.action === "newTask")!.keys;
