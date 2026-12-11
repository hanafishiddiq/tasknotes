import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import AccountGate from "./components/AccountGate";
import AccountNotices from "./components/AccountNotices";
import AccountSettings from "./components/AccountSettings";
import { ACCOUNT_EVENT, RESTORE_RELOAD_WAIT_MS, accountStore, type AccountState } from "./lib/account-api";
import { tauriEvents } from "./test/tauri-events";

// Batch 6, Ticket 03: the Mac app inside an Account. The shell is faked at
// the transport (Tauri's invoke and events). Synthetic people only.
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const call = vi.mocked(invoke);

const ACCOUNT = {
  id: "acct_synthetic", email: "river@example.com", display_name: "River", time_zone: "Asia/Jakarta",
  created_at: 1, last_active_at: 1, quota_bytes: 1_000_000, deleting_at: null,
};

function state(fields: Partial<AccountState> = {}): AccountState {
  return {
    signedIn: true, account: ACCOUNT, origin: "https://tasknotes.example",
    status: { offline: false, loading: false, pending: 0 }, canMove: false, moved: null, ...fields,
  };
}

beforeEach(() => {
  call.mockReset();
  accountStore.setState(null);
  for (const notice of accountStore.get().notices) accountStore.dismiss(notice.id);
});
afterEach(() => cleanup());

describe("signing in", () => {
  it("shows only the way in while signed out, then the app once the browser came back", async () => {
    let finish: (value: AccountState) => void = () => {};
    call.mockImplementation(async (command) => {
      if (command === "account_state") return state({ signedIn: false, account: null, status: null, canMove: true });
      if (command === "sign_in") return new Promise((resolve) => { finish = resolve; });
      return null;
    });
    render(<AccountGate><p>The app</p></AccountGate>);
    const start = await screen.findByRole("button", { name: "Continue with Google" });
    expect(screen.queryByText("The app")).toBeNull();
    // The data already on this Mac is said to be safe and movable later.
    expect(screen.getByText(/stay here, untouched/)).toBeInTheDocument();

    await userEvent.click(start);
    expect(call).toHaveBeenCalledWith("sign_in", undefined);
    expect(await screen.findByText("Finish signing in in your browser…")).toBeInTheDocument();
    await act(async () => finish(state()));
    expect(await screen.findByText("The app")).toBeInTheDocument();
  });

  it("can be cancelled, and says nothing about a cancelled sign-in", async () => {
    call.mockImplementation(async (command) => {
      if (command === "account_state") return state({ signedIn: false, account: null, status: null });
      if (command === "sign_in") throw "Sign-in was cancelled";
      return null;
    });
    render(<AccountGate><p>The app</p></AccountGate>);
    await userEvent.click(await screen.findByRole("button", { name: "Continue with Google" }));
    await screen.findByRole("button", { name: "Continue with Google" });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says it is getting the Account while this Mac's copy is first built", async () => {
    call.mockImplementation(async (command) =>
      command === "account_state" ? state({ status: { offline: false, loading: true, pending: 0 } }) : null);
    render(<AccountGate><p>The app</p></AccountGate>);
    expect(await screen.findByText(/Getting your Tasks and Notes/)).toBeInTheDocument();
    await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "status", status: { offline: false, loading: false, pending: 0 } }));
    expect(await screen.findByText("The app")).toBeInTheDocument();
  });

  it("goes back to the sign-in when the Account ends this Mac's session", async () => {
    let signedIn = true;
    call.mockImplementation(async (command) =>
      command === "account_state" ? state(signedIn ? {} : { signedIn: false, account: null, status: null }) : null);
    render(<AccountGate><p>The app</p></AccountGate>);
    await screen.findByText("The app");
    signedIn = false;
    await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "signedOut" }));
    expect(await screen.findByRole("button", { name: "Continue with Google" })).toBeInTheDocument();
  });
});

describe("the Account's notices in the Task view", () => {
  it("says Offline, read only past the grace, and a refused change like a conflict", async () => {
    call.mockImplementation(async (command) => (command === "account_state" ? state() : null));
    render(<AccountGate><AccountNotices onOpenSettings={() => {}} /></AccountGate>);
    await waitFor(() => expect(accountStore.get().state).not.toBeNull());
    expect(screen.queryByRole("status", { name: "Offline, read only" })).toBeNull();

    await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "status", status: { offline: true, loading: false, pending: 2 } }));
    expect(screen.getByRole("status", { name: "Offline, read only" })).toHaveTextContent(/Quick Capture and Pomodoro still work/);

    await act(() => tauriEvents.emit(ACCOUNT_EVENT, {
      kind: "refused", command: "update_task", code: "revision_conflict",
      message: "This item was changed somewhere else.",
    }));
    const refused = screen.getByRole("alert");
    expect(refused).toHaveTextContent("A change to a Task could not be kept: This item was changed somewhere else.");
    await userEvent.click(within(refused).getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).toBeNull();

    await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "dropped", commands: ["create_task", "update_note"] }));
    expect(screen.getByRole("alert")).toHaveTextContent(
      /2 changes made on this Mac could not be kept.*: Adding a Task; A change to a Note\./);
  });

  it("keeps the dropped changes' notice over the reload a rebuilt copy brings", async () => {
    const reload = vi.fn();
    const location = window.location;
    Object.defineProperty(window, "location", { configurable: true, value: { ...location, reload } });
    try {
      call.mockImplementation(async (command) => (command === "account_state" ? state() : null));
      render(<AccountGate><p>The app</p></AccountGate>);
      await screen.findByText("The app");
      await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "dropped", commands: ["update_task"] }));
      await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "rebuilt" }));
      expect(reload).toHaveBeenCalled();
      // The window the reload brings starts with the notice.
      vi.resetModules();
      const fresh = await import("./lib/account-api");
      expect(fresh.accountStore.get().notices.map((n) => n.text)).toEqual([
        expect.stringMatching(/^A change made on this Mac could not be kept.*: A change to a Task\.$/),
      ]);
      // Once only.
      vi.resetModules();
      expect((await import("./lib/account-api")).accountStore.get().notices).toEqual([]);
    } finally {
      Object.defineProperty(window, "location", { configurable: true, value: location });
    }
  });

  it("waits for a restore made here, then reloads into Settings once this Mac's copy has rebuilt", async () => {
    const reload = vi.fn();
    const location = window.location;
    Object.defineProperty(window, "location", { configurable: true, value: { ...location, reload } });
    try {
      call.mockImplementation(async (command) => (command === "account_state" ? state() : null));
      render(<AccountGate><p>The app</p></AccountGate>);
      await screen.findByText("The app");
      // The copy rebuilt before the restore's answer arrived: wait for it.
      accountStore.beginRestore();
      await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "rebuilt" }));
      expect(reload).not.toHaveBeenCalled();
      accountStore.finishRestore("Your Account was restored to the Snapshot from Dec 9.");
      expect(reload).toHaveBeenCalledTimes(1);
      vi.resetModules();
      const fresh = await import("./lib/account-api");
      expect(fresh.accountStore.get().notices.map((n) => n.text)).toEqual([
        "Your Account was restored to the Snapshot from Dec 9.",
      ]);
      // The window comes back where the restore was asked for, once.
      expect(fresh.takeOpenAfterReload()).toBe("settings");
      expect(fresh.takeOpenAfterReload()).toBeNull();

      // The answer first: the reload waits for the copy's rebuild.
      reload.mockClear();
      accountStore.beginRestore();
      accountStore.finishRestore("Restored again.");
      expect(reload).not.toHaveBeenCalled();
      await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "rebuilt" }));
      expect(reload).toHaveBeenCalledTimes(1);
      vi.resetModules();
      expect((await import("./lib/account-api")).takeOpenAfterReload()).toBe("settings");

      // A refused restore changes nothing, and a later rebuild reloads as before.
      reload.mockClear();
      accountStore.beginRestore();
      accountStore.finishRestore(null);
      expect(reload).not.toHaveBeenCalled();
      await act(() => tauriEvents.emit(ACCOUNT_EVENT, { kind: "rebuilt" }));
      expect(reload).toHaveBeenCalledTimes(1);
      vi.resetModules();
      expect((await import("./lib/account-api")).takeOpenAfterReload()).toBeNull();
    } finally {
      Object.defineProperty(window, "location", { configurable: true, value: location });
    }
  });

  it("reloads into Settings after a restore made here even when this Mac's copy never says it rebuilt", () => {
    const reload = vi.fn();
    const location = window.location;
    Object.defineProperty(window, "location", { configurable: true, value: { ...location, reload } });
    vi.useFakeTimers();
    try {
      // Offline right after the answer: the copy's rebuild does not come.
      accountStore.beginRestore();
      accountStore.finishRestore("Your Account was restored to the Snapshot from Dec 9.");
      vi.advanceTimersByTime(RESTORE_RELOAD_WAIT_MS - 1);
      expect(reload).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
      expect(reload).toHaveBeenCalledTimes(1);
      expect(window.sessionStorage.getItem("tasknotes.open-after-reload")).toBe("settings");
      window.sessionStorage.clear();

      // When the rebuild does come, it alone reloads.
      reload.mockClear();
      accountStore.beginRestore();
      accountStore.finishRestore("Restored again.");
      accountStore.rebuilt();
      expect(reload).toHaveBeenCalledTimes(1);
      vi.advanceTimersByTime(RESTORE_RELOAD_WAIT_MS * 2);
      expect(reload).toHaveBeenCalledTimes(1);
      window.sessionStorage.clear();
    } finally {
      vi.useRealTimers();
      Object.defineProperty(window, "location", { configurable: true, value: location });
    }
  });

  it("offers the data from before Accounts until it is moved", async () => {
    accountStore.setState(state({ canMove: true }));
    const open = vi.fn();
    render(<AccountNotices onOpenSettings={open} />);
    await userEvent.click(screen.getByRole("button", { name: "Move them in Settings" }));
    expect(open).toHaveBeenCalled();
  });

  it("shows nothing without an Account", () => {
    const { container } = render(<AccountNotices onOpenSettings={() => {}} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("the Account in Settings", () => {
  it("names the Account, renames it, and signs out after saying what goes", async () => {
    accountStore.setState(state({ status: { offline: false, loading: false, pending: 3 } }));
    call.mockImplementation(async (command, args) => {
      if (command === "list_agent_keys") return [];
      if (command === "set_display_name") return { ...ACCOUNT, display_name: (args as { name: string }).name };
      if (command === "sign_out") return state({ signedIn: false, account: null, status: null });
      return null;
    });
    render(<AccountSettings active />);
    expect(screen.getByText("Signed in as river@example.com.")).toBeInTheDocument();
    const name = screen.getByRole("textbox", { name: "Display name" });
    await userEvent.clear(name);
    await userEvent.type(name, "River Synthetic");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(call).toHaveBeenCalledWith("set_display_name", { name: "River Synthetic" });
    expect(await screen.findByText("Display name saved.")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Sign out…" }));
    const question = screen.getByRole("group", { name: "Sign out of this Mac?" });
    expect(question).toHaveTextContent("with 3 changes not yet sent, which will be lost");
    expect(call).not.toHaveBeenCalledWith("sign_out", undefined);
    await userEvent.click(within(question).getByRole("button", { name: "Sign out" }));
    expect(call).toHaveBeenCalledWith("sign_out", undefined);
    await waitFor(() => expect(accountStore.get().state?.signedIn).toBe(false));
  });

  it("shows a new Agent Key once, lists keys with their last use, and revokes after asking", async () => {
    accountStore.setState(state());
    let keys = [{ id: "k1", name: "Old agent", created_at: 1, last_used_at: null as number | null }];
    call.mockImplementation(async (command, args) => {
      if (command === "list_agent_keys") return keys;
      if (command === "create_agent_key") {
        const key = { id: "k2", name: (args as { name: string }).name, created_at: 2, last_used_at: Date.UTC(2026, 11, 1) };
        keys = [...keys, key];
        return { key, secret: "tnk_" + "a".repeat(64) };
      }
      if (command === "revoke_agent_key") {
        keys = keys.filter((key) => key.id !== (args as { id: string }).id);
        return null;
      }
      return null;
    });
    render(<AccountSettings active />);
    const list = await screen.findByRole("list", { name: "Agent Keys" });
    expect(within(list).getByText("Never used")).toBeInTheDocument();

    await userEvent.type(screen.getByRole("textbox", { name: "Name" }), "Claude on the laptop");
    await userEvent.click(screen.getByRole("button", { name: "Create key" }));
    const shown = await screen.findByRole("group", { name: "The key Claude on the laptop" });
    expect(shown).toHaveTextContent("tnk_" + "a".repeat(64));
    expect(shown).toHaveTextContent("this is the only time");
    await waitFor(() => expect(within(screen.getByRole("list", { name: "Agent Keys" })).getAllByRole("listitem")).toHaveLength(2));
    expect(screen.getByText(/^Last used/)).toBeInTheDocument();
    await userEvent.click(within(shown).getByRole("button", { name: "Done" }));
    expect(screen.queryByText("tnk_" + "a".repeat(64))).toBeNull();

    await userEvent.click(screen.getByRole("button", { name: "Revoke Old agent" }));
    const ask = screen.getByRole("group", { name: "Revoke Old agent?" });
    await userEvent.click(within(ask).getByRole("button", { name: "Revoke" }));
    expect(call).toHaveBeenCalledWith("revoke_agent_key", { id: "k1" });
    await waitFor(() => expect(within(screen.getByRole("list", { name: "Agent Keys" })).getAllByRole("listitem")).toHaveLength(1));
  });

  it("moves the data from before Accounts after showing its counts, then shows them before and after", async () => {
    accountStore.setState(state({ canMove: true }));
    const before = { tasks: 127, notes: 4, images: 2, audit_entries: 900 };
    call.mockImplementation(async (command) => {
      if (command === "list_agent_keys") return [];
      if (command === "prepare_move") return { before, backup: "/synthetic/before-account/tasknotes-1.db" };
      if (command === "send_move") return { before, after: before, backup: "/synthetic/before-account/tasknotes-1.db" };
      if (command === "account_state") return state({ canMove: false, moved: { accountId: ACCOUNT.id, movedAt: Date.UTC(2026, 11, 11), report: { before, after: before, backup: "/synthetic/before-account/tasknotes-1.db" } } });
      return null;
    });
    render(<AccountSettings active />);
    await userEvent.click(screen.getByRole("button", { name: "Read the data on this Mac…" }));
    const onMac = await screen.findByRole("table", { name: "Rows on this Mac" });
    expect(within(onMac).getByRole("row", { name: "Tasks 127" })).toBeInTheDocument();
    expect(call).not.toHaveBeenCalledWith("send_move", undefined);

    await userEvent.click(screen.getByRole("button", { name: "Move into my Account" }));
    const counted = await screen.findByRole("table", { name: "Rows before and after the move" });
    expect(within(counted).getByRole("row", { name: "Tasks 127 127" })).toBeInTheDocument();
    expect(within(counted).getByRole("row", { name: "History entries 900 900" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Every table arrived with the same number of rows");
  });

  it("shows nothing without an Account", () => {
    const { container } = render(<AccountSettings active />);
    expect(container).toBeEmptyDOMElement();
  });
});
