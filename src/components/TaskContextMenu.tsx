import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Check, ChevronRight, Trash2 } from "lucide-react";
import type { Difficulty, Priority, StatusChoice, Task } from "../lib/task-api";
import { statusChoiceOf } from "../lib/task-api";
import {
  DIFFICULTY_ORDER, DIFFICULTY_VIEW, PRIORITY_ORDER, PRIORITY_VIEW, statusChoiceLabel, statusChoiceState,
} from "../lib/task-visuals";
import { fitInWindow } from "../lib/fit-in-window";

/** Where the Task menu opens: the pointer, or under the row for the keyboard. */
export interface MenuPoint {
  x: number;
  y: number;
}

/** The status choices in the order the owner agreed for the menu (Q20). */
const MENU_STATUS: StatusChoice[] = ["ready", "in_progress", "completed", "wont_do"];
/** Space kept between a sheet and the window's edges. */
const EDGE = 4;
/** The Priority sheet sits this far from its item, and lifts so its first level lines up with it (padding + hairline). */
const SUBMENU_GAP = 2;
const SUBMENU_LIFT = 5;
/** Pointing at another item closes Priority only after this, so a diagonal move toward it keeps it open. */
const SUBMENU_CLOSE_MS = 250;
/** Move to: each level of a nested List sits this much further in, past the item's own 6px. */
const LIST_INDENT = 16;

/** A place Move to offers (batch 5): Inbox (id null) or a List, shown as a tree. */
export interface MovePlace {
  id: string | null;
  /** Its own name, shown. */
  label: string;
  /** Its path, "Work › Reports", read: names repeat across parents. */
  path: string;
  depth: number;
}

interface TaskContextMenuProps {
  task: Task;
  at: MenuPoint;
  expanded: boolean;
  /** The Task has unsaved edits, or a save is on its way: choices that change it wait. */
  changesHeld: boolean;
  onOpenToggle: () => void;
  onStatus: (choice: StatusChoice) => void;
  onPriority: (priority: Priority) => void;
  /** Batch 5: the open Task's Difficulty control's change; null is No difficulty. */
  onDifficulty: (difficulty: Difficulty | null) => void;
  /** Batch 5: Inbox and every List not in Removed, in tree order; the Task's own is ticked. */
  movePlaces: MovePlace[];
  onMove: (listId: string | null) => void;
  /** Lists the Task may also be shown in (batch 4): not its own, nor one it is in already. */
  showInChoices: { id: string; label: string }[];
  onShowIn: (listId: string) => void;
  onRemove: () => void;
  /** Closes it; `refocus` puts focus back where it was when the menu opened. */
  onClose: (refocus: boolean) => void;
}

/** One line of a sheet. */
type Entry =
  | { kind: "separator" }
  | {
    kind: "choice";
    key: string;
    label: string;
    role: "menuitem" | "menuitemradio";
    checked?: boolean;
    disabled: boolean;
    reason?: string;
    icon?: ReactNode;
    className?: string;
    /** Read in place of the label (a List's path). */
    ariaLabel?: string;
    /** Levels in, for a nested List in Move to. */
    depth?: number;
    /** Priority or Also show in: it opens a second sheet instead of choosing. */
    submenu?: Submenu;
    run: () => void;
  };
type Choice = Extract<Entry, { kind: "choice" }>;
type Submenu = "priority" | "difficulty" | "move" | "lists";
const SUBMENU_LABEL: Record<Submenu, string> = {
  priority: "Priority", difficulty: "Difficulty", move: "Move to", lists: "Also show in",
};

/** Where a sheet of this size fits in the window, as near the asked point as it can. */
const fitted = (x: number, y: number, width: number, height: number) => fitInWindow(x, y, width, height, EDGE);

/**
 * The keys every sheet shares: arrows over the enabled items (wrapping), Home and End.
 * Returns whether it took the key.
 */
function moveFocus(sheet: HTMLElement | null, event: KeyboardEvent<HTMLElement>): boolean {
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return false;
  event.preventDefault();
  const items = [...(sheet?.querySelectorAll<HTMLElement>(":scope > [role^='menuitem']:not([aria-disabled='true'])") ?? [])];
  if (items.length === 0) return true;
  const at = items.indexOf(document.activeElement as HTMLElement);
  const next = event.key === "Home" ? 0
    : event.key === "End" ? items.length - 1
    : event.key === "ArrowDown" ? (at + 1) % items.length
    : (at - 1 + items.length) % items.length;
  items[next].focus();
  return true;
}

/**
 * The Task menu (batch 3, Ticket 03): right-click or Shift+F10 on a Task row.
 * A sheet in the app's own look (Q21), every choice the existing control's
 * change (Q22). It holds focus while open, gives it back after a choice, and
 * closes on a click elsewhere, scrolling, resizing, the window losing focus or
 * any ⌘ shortcut, which then goes on to do its own work.
 */
export default function TaskContextMenu({
  task, at, expanded, changesHeld, onOpenToggle, onStatus, onPriority, onDifficulty, movePlaces, onMove,
  showInChoices, onShowIn, onRemove, onClose,
}: TaskContextMenuProps) {
  const sheet = useRef<HTMLDivElement>(null);
  const levelsSheet = useRef<HTMLDivElement>(null);
  const submenuItems = useRef(new Map<Submenu, HTMLButtonElement>());
  const closeLevelsTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const reasonId = useId();
  const [place, setPlace] = useState({ left: at.x, top: at.y });
  // The Priority sheet: open or not, whether it takes focus, and where it fits once on screen.
  const [levels, setLevels] = useState<{ which: Submenu; focus: boolean } | null>(null);
  const [levelsPlace, setLevelsPlace] = useState<{ left: number; top: number } | null>(null);
  const latestClose = useRef(onClose);
  latestClose.current = onClose;

  const current = statusChoiceOf(task);
  const choose = (run: () => void) => () => {
    onClose(true);
    run();
  };
  const entries: Entry[] = [
    { kind: "choice", key: "open", label: expanded ? "Close" : "Open", role: "menuitem", disabled: false, run: choose(onOpenToggle) },
    { kind: "separator" },
    ...MENU_STATUS.map((choice): Entry => {
      const { disabled, reason } = statusChoiceState(task, choice);
      return {
        kind: "choice", key: choice, label: statusChoiceLabel(choice), role: "menuitemradio",
        checked: choice === current, disabled: changesHeld || disabled, reason,
        run: choose(() => { if (choice !== current) onStatus(choice); }),
      };
    }),
    { kind: "separator" },
    { kind: "choice", key: "priority", label: "Priority", role: "menuitem", disabled: changesHeld, submenu: "priority", run: () => openLevels("priority", true) },
    // Batch 5 (owner, 2026-12-09): Difficulty and Move to, as the open Task's controls change them.
    { kind: "choice", key: "difficulty", label: "Difficulty", role: "menuitem", disabled: changesHeld, submenu: "difficulty", run: () => openLevels("difficulty", true) },
    { kind: "choice", key: "move", label: "Move to", role: "menuitem", disabled: changesHeld, submenu: "move", run: () => openLevels("move", true) },
    {
      kind: "choice", key: "lists", label: "Also show in", role: "menuitem",
      disabled: changesHeld || showInChoices.length === 0, submenu: "lists", run: () => openLevels("lists", true),
    },
    { kind: "separator" },
    {
      kind: "choice", key: "remove", label: "Move to Removed", role: "menuitem", disabled: changesHeld,
      icon: <Trash2 size={13} aria-hidden="true" />, className: "task-menu-item--remove", run: choose(onRemove),
    },
  ];
  // The same orders as the open Task's controls.
  const levelEntries: Choice[] = levels?.which === "lists"
    ? showInChoices.map((list) => ({
      kind: "choice", key: `list-${list.id}`, label: list.label, role: "menuitem", disabled: false,
      run: choose(() => onShowIn(list.id)),
    }))
    : levels?.which === "difficulty"
    ? [null, ...DIFFICULTY_ORDER].map((difficulty): Choice => ({
      kind: "choice", key: `difficulty-${difficulty ?? "none"}`,
      label: difficulty ? DIFFICULTY_VIEW[difficulty].label : "No difficulty", role: "menuitemradio",
      checked: difficulty === (task.difficulty ?? null), disabled: false,
      run: choose(() => { if (difficulty !== (task.difficulty ?? null)) onDifficulty(difficulty); }),
    }))
    : levels?.which === "move"
    ? [
      // A Task whose List is not loaded yet keeps its place ticked, as the List control does.
      ...(task.listId && !movePlaces.some((place) => place.id === task.listId)
        ? [{
          kind: "choice", key: "move-current", label: "Current List (not loaded)", role: "menuitemradio",
          checked: true, disabled: true, run: () => {},
        } satisfies Choice]
        : []),
      ...movePlaces.map((place): Choice => ({
        kind: "choice", key: `move-${place.id ?? "inbox"}`, label: place.label,
        // A nested List is read, and shows on hover, by its path; a top-level one needs no more.
        ariaLabel: place.path === place.label ? undefined : place.path,
        depth: place.depth, role: "menuitemradio", checked: place.id === (task.listId ?? null), disabled: false,
        run: choose(() => { if (place.id !== (task.listId ?? null)) onMove(place.id); }),
      })),
    ]
    : PRIORITY_ORDER.map((priority) => ({
      kind: "choice", key: `priority-${priority}`, label: PRIORITY_VIEW[priority].label, role: "menuitemradio",
      checked: priority === task.priority, disabled: false,
      run: choose(() => { if (priority !== task.priority) onPriority(priority); }),
    }));

  useLayoutEffect(() => {
    const element = sheet.current;
    if (!element) return;
    setPlace(fitted(at.x, at.y, element.offsetWidth, element.offsetHeight));
    element.querySelector<HTMLElement>("[role^='menuitem']:not([aria-disabled='true'])")?.focus();
  }, [at.x, at.y]);

  useEffect(() => {
    const inside = (target: EventTarget | null) =>
      target instanceof Node && (sheet.current?.contains(target) || levelsSheet.current?.contains(target));
    const away = (event: Event) => { if (!inside(event.target)) latestClose.current(false); };
    const leave = () => latestClose.current(false);
    // A long Move to scrolls inside itself; only scrolling elsewhere closes the menu.
    const scrolled = (event: Event) => { if (!inside(event.target)) leave(); };
    document.addEventListener("pointerdown", away, true);
    document.addEventListener("scroll", scrolled, true);
    window.addEventListener("resize", leave);
    window.addEventListener("blur", leave);
    return () => {
      clearTimeout(closeLevelsTimer.current);
      document.removeEventListener("pointerdown", away, true);
      document.removeEventListener("scroll", scrolled, true);
      window.removeEventListener("resize", leave);
      window.removeEventListener("blur", leave);
    };
  }, []);

  // Placed once it is on screen, with its real size: beside Priority, to the left
  // when there is no room on the right, and never past the window's bottom.
  useLayoutEffect(() => {
    const element = levelsSheet.current;
    const item = levels ? submenuItems.current.get(levels.which) : undefined;
    if (!levels || !element || !item) {
      setLevelsPlace(null);
      return;
    }
    const box = item.getBoundingClientRect();
    const width = element.offsetWidth;
    const right = box.right + SUBMENU_GAP;
    const x = right + width + EDGE > window.innerWidth ? box.left - width - SUBMENU_GAP : right;
    setLevelsPlace(fitted(x, box.top - SUBMENU_LIFT, width, element.offsetHeight));
    if (levels.focus) {
      (element.querySelector<HTMLElement>("[aria-checked='true']")
        ?? element.querySelector<HTMLElement>("[role^='menuitem']"))?.focus();
    }
  }, [levels]);

  function openLevels(which: Submenu, focus: boolean) {
    clearTimeout(closeLevelsTimer.current);
    if (!changesHeld) setLevels({ which, focus });
  }

  function closeLevels() {
    clearTimeout(closeLevelsTimer.current);
    const which = levels?.which;
    setLevels(null);
    if (which) submenuItems.current.get(which)?.focus();
  }

  /** Any ⌘ or Ctrl shortcut closes the menu and then does its own work. */
  function shortcutCloses(event: KeyboardEvent<HTMLDivElement>): boolean {
    if (!event.metaKey && !event.ctrlKey) return false;
    onClose(false);
    return true;
  }

  function onKey(event: KeyboardEvent<HTMLDivElement>) {
    if (shortcutCloses(event) || moveFocus(sheet.current, event)) return;
    const opener = [...submenuItems.current].find(([, element]) => element === document.activeElement);
    if (event.key === "ArrowRight" && opener) {
      event.preventDefault();
      openLevels(opener[0], true);
    } else if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      onClose(true);
    }
  }

  function onLevelsKey(event: KeyboardEvent<HTMLDivElement>) {
    if (shortcutCloses(event)) return;
    event.stopPropagation();
    if (moveFocus(levelsSheet.current, event)) return;
    if (event.key === "ArrowLeft" || event.key === "Escape") {
      event.preventDefault();
      closeLevels();
    } else if (event.key === "Tab") {
      event.preventDefault();
      onClose(true);
    }
  }

  const item = (choice: Choice, inLevels: boolean) => (
    <button
      key={choice.key}
      ref={choice.submenu ? (element) => {
        if (element) submenuItems.current.set(choice.submenu!, element);
        else submenuItems.current.delete(choice.submenu!);
      } : undefined}
      type="button"
      role={choice.role}
      tabIndex={-1}
      className={`task-menu-item ${choice.className ?? ""}`}
      aria-label={choice.ariaLabel}
      style={choice.depth ? { paddingLeft: 6 + LIST_INDENT * choice.depth } : undefined}
      aria-checked={choice.role === "menuitemradio" ? Boolean(choice.checked) : undefined}
      aria-disabled={choice.disabled || undefined}
      aria-haspopup={choice.submenu ? "menu" : undefined}
      aria-expanded={choice.submenu ? levels?.which === choice.submenu : undefined}
      aria-describedby={choice.reason ? `${reasonId}-${choice.key}` : undefined}
      title={choice.reason ?? choice.ariaLabel}
      onMouseEnter={(event) => {
        if (choice.disabled) return;
        // The pointer is already over it: focusing must not scroll a long sheet.
        event.currentTarget.focus({ preventScroll: true });
        if (choice.submenu) openLevels(choice.submenu, false);
        else if (!inLevels && levels) {
          clearTimeout(closeLevelsTimer.current);
          closeLevelsTimer.current = setTimeout(() => setLevels(null), SUBMENU_CLOSE_MS);
        }
      }}
      onClick={() => { if (!choice.disabled) choice.run(); }}
    >
      <span className="task-menu-mark" aria-hidden="true">
        {choice.checked ? <Check size={13} strokeWidth={2.5} /> : choice.icon}
      </span>
      <span className="task-menu-label">{choice.label}</span>
      {choice.submenu && <ChevronRight size={13} aria-hidden="true" />}
      {choice.reason && <span id={`${reasonId}-${choice.key}`} hidden>{choice.reason}</span>}
    </button>
  );

  return (
    <>
      <div ref={sheet} className="task-menu" role="menu" aria-label={`Actions for “${task.title}”`}
        style={{ left: place.left, top: place.top }} onKeyDown={onKey}
        onContextMenu={(event) => event.preventDefault()}>
        {entries.map((entry, index) => entry.kind === "separator"
          ? <div key={`separator-${index}`} className="task-menu-separator" role="separator" />
          : item(entry, false))}
      </div>
      {levels && (
        <div ref={levelsSheet} className="task-menu" role="menu" aria-label={SUBMENU_LABEL[levels.which]}
          // Off screen until placed with its real size.
          style={levelsPlace ?? { left: -9999, top: -9999 }} onKeyDown={onLevelsKey}
          onMouseEnter={() => clearTimeout(closeLevelsTimer.current)}
          onContextMenu={(event) => event.preventDefault()}>
          {levelEntries.map((entry) => item(entry, true))}
        </div>
      )}
    </>
  );
}
