import { useEffect, useRef, useSyncExternalStore } from "react";
import { transport } from "./transport";

/**
 * The website on a phone (batch 6, Ticket 04). Below 768 px the window has
 * one column: the sidebar is a drawer, an open Task a full-screen sheet, and
 * Notes show the list or the Note. `data-phone` on the page turns on
 * `src/web/phone.css`. The Mac app never has it, however
 * narrow its window: the layout belongs to the website.
 */
const NARROW = "(max-width: 767px)";

const narrow = transport.capabilities.website && typeof window.matchMedia === "function"
  ? window.matchMedia(NARROW) : null;

const isPhone = () => narrow?.matches ?? false;

function mark() {
  document.documentElement.toggleAttribute("data-phone", isPhone());
}

function subscribe(changed: () => void) {
  narrow?.addEventListener("change", changed);
  return () => narrow?.removeEventListener("change", changed);
}

export const usePhone = () => useSyncExternalStore(subscribe, isPhone);

if (narrow) {
  mark();
  narrow.addEventListener("change", mark);
  followKeyboard();
  dragByTouch();
}

/**
 * Safari on iOS lays its keyboard over the page instead of making the page
 * shorter, so the end of a long Task could not be scrolled into view. The
 * phone rules take `--keyboard` off the height; elsewhere it stays 0.
 */
function followKeyboard() {
  const seen = window.visualViewport;
  if (!seen) return;
  const measure = () => {
    // A pinch zoom makes it smaller too, and is no keyboard.
    const covered = seen.scale > 1.01 ? 0 : Math.max(0, Math.round(window.innerHeight - seen.height));
    document.documentElement.style.setProperty("--keyboard", `${covered}px`);
  };
  seen.addEventListener("resize", measure);
}

const HOLD_MS = 400;
const STILL_PX = 8;

/**
 * Reordering by finger: hold a Task, List or Note Folder that can be moved,
 * then drag. A plain swipe still scrolls. The rows' own drag (`useRowDrag`)
 * listens to the mouse, so the finger is told to it as one.
 */
function dragByTouch() {
  let hold: { row: Element; x: number; y: number; timer: number; held: boolean } | null = null;

  const say = (type: string, target: EventTarget, touch: { clientX: number; clientY: number }) => {
    target.dispatchEvent(new MouseEvent(type, {
      bubbles: true, cancelable: true, button: 0, clientX: touch.clientX, clientY: touch.clientY,
    }));
  };
  const letGo = () => {
    if (hold) window.clearTimeout(hold.timer);
    hold = null;
  };

  document.addEventListener("touchstart", (event) => {
    if (hold?.held) say("mouseup", window, event.changedTouches[0]);
    letGo();
    const row = isPhone() && event.touches.length === 1
      ? (event.target as Element).closest?.("[data-drag-row] .task-open, [data-drag-row] .folder") : null;
    if (!row) return;
    const { clientX: x, clientY: y } = event.touches[0];
    const mine = { row, x, y, held: false, timer: 0 };
    mine.timer = window.setTimeout(() => {
      mine.held = true;
      say("mousedown", row, { clientX: x, clientY: y });
    }, HOLD_MS);
    hold = mine;
  }, { passive: true });

  document.addEventListener("touchmove", (event) => {
    if (!hold) return;
    const touch = event.touches[0];
    if (hold.held && !event.cancelable) {
      // The page is still scrolling from the swipe before: this finger only stops it.
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
      say("mouseup", window, touch);
      letGo();
    } else if (hold.held) {
      event.preventDefault();
      say("mousemove", window, touch);
    } else if (Math.hypot(touch.clientX - hold.x, touch.clientY - hold.y) > STILL_PX) letGo();
  }, { passive: false });

  const end = (event: TouchEvent) => {
    if (hold?.held) {
      // The finger's own click must not open the row it moved.
      if (event.cancelable) event.preventDefault();
      if (event.type === "touchcancel") {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
      }
      say("mouseup", window, event.changedTouches[0]);
    }
    letGo();
  };
  document.addEventListener("touchend", end, { passive: false });
  document.addEventListener("touchcancel", end, { passive: false });
  // Android opens the Task menu on the same hold; the sheet has all it offers.
  document.addEventListener("contextmenu", (event) => {
    if (!hold) return;
    event.preventDefault();
    event.stopPropagation();
  }, true);
}

/*
 * The phone's Back button and back swipe close what is on top (a sheet, the
 * drawer, an open Note) instead of leaving Tasknotes. While anything is open
 * the history holds one entry of its own; Back spends it, and it is put back
 * if something is still open underneath.
 */
const layers: { close: () => void }[] = [];
let entry = Boolean((window.history.state as { tasknotesLayer?: boolean } | null)?.tasknotesLayer);
let settling: number | undefined;
let leavingEntry = false;

// After the clicks and renders of this turn: a sheet that opens as the drawer closes keeps one entry.
function settle() {
  window.clearTimeout(settling);
  settling = window.setTimeout(() => {
    if (leavingEntry) return;
    if (layers.length > 0 && !entry) {
      window.history.pushState({ tasknotesLayer: true }, "");
      entry = true;
    } else if (layers.length === 0 && entry) {
      leavingEntry = true;
      window.history.back();
    }
  });
}

if (narrow) {
  window.addEventListener("popstate", () => {
    entry = Boolean((window.history.state as { tasknotesLayer?: boolean } | null)?.tasknotesLayer);
    if (leavingEntry) leavingEntry = false;
    else if (!entry) layers[layers.length - 1]?.close();
    settle();
  });
  // A reload keeps the entry, though nothing is open any more.
  settle();
}

/** While `open`, Back calls `close`. */
export function useBackCloses(open: boolean, close: () => void) {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!open || !narrow) return;
    const layer = { close: () => latest.current() };
    layers.push(layer);
    settle();
    return () => {
      layers.splice(layers.indexOf(layer), 1);
      settle();
    };
  }, [open]);
}
