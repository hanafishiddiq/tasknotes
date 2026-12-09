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
  };
}

/** The keyboard shortcuts: Settings lists them, useShortcuts handles the ⌘ ones. */
export const SHORTCUTS: Shortcut[] = [
  { keys: "⌘K", label: "Command palette", command: { key: "k", action: "palette" } },
  { keys: "⌘N", label: "New task", command: { key: "n", action: "newTask" } },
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
];

/** How Settings and notices name the New task shortcut. */
/** ⌘↵, with Ctrl+Return as a quiet alias: save (or add) the edit group the key was pressed in. */
export function isSaveShortcut(event: {
  key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean;
  nativeEvent: { isComposing: boolean };
}): boolean {
  return event.key === "Enter" && (event.metaKey || event.ctrlKey) && !event.altKey &&
    !event.shiftKey && !event.nativeEvent.isComposing;
}

export const newTaskKeys = SHORTCUTS.find((shortcut) => shortcut.command?.action === "newTask")!.keys;
