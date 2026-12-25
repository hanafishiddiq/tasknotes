import { useSyncExternalStore } from "react";
import { invoke } from "./invoke";
import { transport } from "./transport";

/** The Account as the Directory describes it (the core's `directory::AccountInfo`). */
export interface AccountInfo {
  id: string;
  email: string;
  display_name: string;
  time_zone: string | null;
  created_at: number;
  last_active_at: number;
  quota_bytes: number;
  deleting_at: number | null;
}

/** The connection, as the session sees it. */
export interface AccountStatus {
  /** Past the grace: the "Offline — your changes are sent when you're back" banner. */
  offline: boolean;
  /** This Mac's copy is being built from the Account. */
  loading: boolean;
  /** Changes made here and not yet confirmed. */
  pending: number;
  /** The copy outlives this window; without it, Offline is read only and a closed tab loses what waits. */
  kept?: boolean;
}

/** What Offline means here: a copy that goes with its tab takes no change it could lose. */
export function offlineText(status: AccountStatus): string {
  return status.kept === false
    ? "Offline — this browser cannot keep changes, so nothing can be changed until you're back."
    : "Offline — your changes are sent when you're back.";
}

export type Counts = Record<string, number>;

export interface MoveReport {
  before: Counts;
  after: Counts;
  backup: string;
}

export interface AccountState {
  /** Not known yet whether this Mac is signed in: the Keychain may be asking the person. */
  opening: boolean;
  signedIn: boolean;
  account: AccountInfo | null;
  origin: string;
  status: AccountStatus | null;
  /** Data from before Accounts is on this Mac and has not been moved. */
  canMove: boolean;
  moved: { accountId: string; movedAt: number; report: MoveReport } | null;
}

export interface AgentKey {
  id: string;
  name: string;
  created_at: number;
  last_used_at: number | null;
}

/** Sent by the shell whenever something about the Account changes. */
export const ACCOUNT_EVENT = "tasknotes://account";

export type AccountEvent =
  /** `opening` is over: ask for the state again. */
  | { kind: "opened" }
  | { kind: "status"; status: AccountStatus }
  | { kind: "applied"; outside: boolean }
  /** More of the Account is here while the copy is first built. */
  | { kind: "filling"; table: string }
  | { kind: "refused"; command: string; code: string; message: string }
  | { kind: "overwritten"; count: number }
  | { kind: "notice"; notice: ChangeNotice }
  | { kind: "rebuilt" }
  | { kind: "signedOut" };

/** What a change of this Mac's left to be told once (the core's `overwritten::Notice`). */
export type ChangeNotice =
  | { notice: "overwritten"; kind: string; id: string; field: string }
  | { notice: "kept_in_removed"; kind: string; id: string }
  | { notice: "renamed"; kind: string; id: string; name: string };

/** A value an edit made elsewhere replaced (the core's `OverwrittenVersion`). */
export interface OverwrittenVersion {
  id: string;
  /** task, note, list, note_folder, subtask, link, also_in, or new for a whole change. */
  kind: string;
  itemId: string;
  field: string;
  value: unknown;
  editedAt: number;
  writer: string;
  writerName: string;
  overwrittenAt: number;
  dismissedAt: number | null;
  itemTitle: string | null;
}

export const accountApi = {
  state: () => invoke<AccountState>("account_state"),
  /** Opens the browser and resolves once it came back to this Mac. */
  signIn: () => invoke<AccountState>("sign_in"),
  cancelSignIn: () => invoke<void>("cancel_sign_in"),
  signOut: () => invoke<AccountState>("sign_out"),
  setDisplayName: (name: string) => invoke<AccountInfo>("set_display_name", { name }),
  keys: () => invoke<AgentKey[]>("list_agent_keys"),
  /** The secret is in this answer only. */
  createKey: (name: string) => invoke<{ key: AgentKey; secret: string }>("create_agent_key", { name }),
  revokeKey: (id: string) => invoke<void>("revoke_agent_key", { id }),
  prepareMove: () => invoke<{ before: Counts; backup: string }>("prepare_move"),
  sendMove: () => invoke<MoveReport>("send_move"),
  overwritten: (dismissed: boolean) => invoke<OverwrittenVersion[]>("list_overwritten", { dismissed }),
  countOverwritten: () => invoke<number>("count_overwritten"),
  bringBack: (id: string) => invoke<unknown>("bring_back_overwritten", { id }),
  dismissOverwritten: (id: string) => invoke<unknown>("dismiss_overwritten", { id }),
  undismissOverwritten: (id: string) => invoke<unknown>("undismiss_overwritten", { id }),
};

export function listenForAccount(handler: (event: AccountEvent) => void) {
  return transport.listen<AccountEvent>(ACCOUNT_EVENT, ({ payload }) => handler(payload));
}

/** A change the Account refused, or changes a rebuild let go: shown like a conflict. */
export interface AccountNotice {
  id: number;
  text: string;
}

interface Snapshot {
  state: AccountState | null;
  notices: AccountNotice[];
  /** Bumped when Overwritten Versions may have changed, so Settings reads again. */
  overwritten: number;
}

/**
 * What the window knows of its Account, kept by the account gate
 * (`AccountGate`) and read by any view. Empty without the gate (the window
 * tests), so nothing about Accounts shows there.
 */
const KEPT_NOTICES = "tasknotes.account-notices";
/** The view a reload after this window's restore opens (batch 6, Ticket 08). */
const OPEN_AFTER_RELOAD = "tasknotes.open-after-reload";

/**
 * Where the window opens after the reload a restore made here brought:
 * Settings, where it was asked for. Read once; null otherwise.
 */
export function takeOpenAfterReload(): "settings" | null {
  try {
    const kept = window.sessionStorage.getItem(OPEN_AFTER_RELOAD);
    window.sessionStorage.removeItem(OPEN_AFTER_RELOAD);
    return kept === "settings" ? kept : null;
  } catch {
    return null;
  }
}

/**
 * How long a window that restored its Account waits for this Mac's copy to
 * say it rebuilt before reloading anyway: offline, the rebuild comes only
 * later, and the window must not stay locked meanwhile.
 */
export const RESTORE_RELOAD_WAIT_MS = 20_000;

/** Notices kept over a reload (a rebuilt copy reloads the window). */
function keptNotices(): AccountNotice[] {
  try {
    const kept = window.sessionStorage.getItem(KEPT_NOTICES);
    window.sessionStorage.removeItem(KEPT_NOTICES);
    return kept ? (JSON.parse(kept) as AccountNotice[]) : [];
  } catch {
    return [];
  }
}

export const accountStore = (() => {
  let snapshot: Snapshot = { state: null, notices: keptNotices(), overwritten: 0 };
  let nextNotice = snapshot.notices.reduce((most, n) => Math.max(most, n.id), 0) + 1;
  const listeners = new Set<() => void>();
  // A restore asked for in this window is waiting for its answer, and the
  // copy may rebuild before it arrives.
  let restoring = false;
  let rebuiltMeanwhile = false;
  let restoredHere = false;
  let reloadAnyway: ReturnType<typeof setTimeout> | undefined;
  const keepForReload = () => {
    try {
      window.sessionStorage.setItem(KEPT_NOTICES, JSON.stringify(snapshot.notices));
      if (restoredHere) window.sessionStorage.setItem(OPEN_AFTER_RELOAD, "settings");
    } catch {
      // Without storage the notices go with the reload.
    }
  };
  const reload = () => {
    clearTimeout(reloadAnyway);
    reloadAnyway = undefined;
    keepForReload();
    restoredHere = false;
    window.location.reload();
  };
  const set = (next: Snapshot) => {
    snapshot = next;
    for (const listener of listeners) listener();
  };
  return {
    get: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    setState: (state: AccountState | null) => set({ ...snapshot, state }),
    setStatus(status: AccountStatus) {
      if (snapshot.state) set({ ...snapshot, state: { ...snapshot.state, status } });
    },
    notice(text: string) {
      set({ ...snapshot, notices: [...snapshot.notices.slice(-2), { id: nextNotice++, text }] });
    },
    overwrittenChanged: () => set({ ...snapshot, overwritten: snapshot.overwritten + 1 }),
    dismiss: (id: number) => set({ ...snapshot, notices: snapshot.notices.filter((n) => n.id !== id) }),
    /**
     * This Mac's copy was built anew (a restore, here or elsewhere): every
     * view reads everything again through a reload that keeps the notices.
     * While a restore asked for here waits for its answer, the reload waits
     * with it.
     */
    rebuilt() {
      if (restoring) rebuiltMeanwhile = true;
      else reload();
    },
    /** A restore asked for in this window has been sent. */
    beginRestore() {
      restoring = true;
      rebuiltMeanwhile = false;
    },
    /**
     * Its answer: `notice` names what happened, or null when it was
     * refused. A restore that happened reloads the window into Settings
     * once this Mac's copy has rebuilt, as every other device's does, or
     * after `RESTORE_RELOAD_WAIT_MS` when that does not come.
     */
    finishRestore(notice: string | null) {
      restoring = false;
      if (notice !== null) {
        restoredHere = true;
        set({ ...snapshot, notices: [...snapshot.notices.slice(-2), { id: nextNotice++, text: notice }] });
      }
      if (rebuiltMeanwhile) {
        rebuiltMeanwhile = false;
        reload();
      } else if (notice !== null) {
        reloadAnyway = setTimeout(reload, RESTORE_RELOAD_WAIT_MS);
      }
    },
  };
})();

export function useAccount(): Snapshot {
  return useSyncExternalStore(accountStore.subscribe, accountStore.get);
}

/** The core's command names as the person knows them, for a refusal. */
const ACTIONS: Record<string, string> = {
  create_task: "Adding a Task",
  update_task: "A change to a Task",
  change_task: "A change to a Task",
  record_progress: "Progress on a Task",
  update_task_details: "A change to a Task",
  move_task: "Moving a Task",
  reorder_task: "Reordering a Task",
  set_task_removed: "Moving a Task to Removed",
  create_note: "Adding a Note",
  update_note: "A change to a Note",
  add_task_image: "An image",
  add_stored_task_image: "An image",
  record_pomodoro_session: "A Pomodoro Session",
};

export function refusalText(command: string, message: string): string {
  const action = ACTIONS[command] ?? "A change";
  return `${action} could not be kept: ${message} This window shows your Account as it is now.`;
}

/** Told once when edits of this Mac's lost to later ones made elsewhere. */
export function overwrittenText(count: number): string {
  return `${count === 1 ? "1 edit was" : `${count} edits were`} overwritten — see Settings › Overwritten.`;
}

const KINDS: Record<string, string> = {
  task: "Task", note: "Note", list: "List", note_folder: "Note Folder", subtask: "subtask",
  link: "link", also_in: "Task", settings: "setting", view_sort: "sort",
};

/** A notice a change of this Mac's left, in the person's words. */
export function changeNoticeText(notice: ChangeNotice): string | null {
  const kind = KINDS[notice.kind] ?? "item";
  switch (notice.notice) {
    case "kept_in_removed":
      return `Your change went into a ${kind} that was moved to Removed elsewhere; it stays in Removed with your change.`;
    case "renamed":
      return `A ${kind} with that name was added elsewhere, so yours is called “${notice.name}”.`;
    // Counted, and told by the "overwritten" event once.
    case "overwritten":
      return null;
  }
}
