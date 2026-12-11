import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import DataSettings from "./components/DataSettings";
import type { SnapshotEntry } from "./lib/data-api";
import { accountStore } from "./lib/account-api";
import { invoke as appInvoke } from "./lib/invoke";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const call = vi.mocked(invoke);

/** Synthetic Snapshots only; the rules (retention, restore) are the core's and the Worker's. */
let snapshots: SnapshotEntry[];
const snapshot = (id: string, kind: SnapshotEntry["kind"], takenAt: number, sizeBytes = 48_213): SnapshotEntry => ({
  id, kind, takenAt, sizeBytes,
});
const DEC_11 = Date.UTC(2026, 11, 11, 9, 15);
const DEC_10 = Date.UTC(2026, 11, 10, 18, 0);
const DEC_9 = Date.UTC(2026, 11, 9, 7, 30);
const when = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

beforeEach(() => {
  // As the Worker lists them: by id, oldest first.
  snapshots = [
    snapshot("s-manual", "manual", DEC_9, 900),
    snapshot("s-pre", "pre_restore", DEC_10, 1_250_000),
    snapshot("s-daily", "daily", DEC_11),
  ];
  accountStore.finishRestore(null);
  call.mockReset();
  call.mockImplementation(async (command, args) => {
    const body = (args ?? {}) as Record<string, any>;
    switch (command) {
      case "list_snapshots": return snapshots.map((s) => ({ ...s }));
      case "take_snapshot": {
        const made = snapshot("s-new", "manual", DEC_11 + 60_000);
        snapshots = [...snapshots, made];
        return made;
      }
      case "restore_snapshot":
        return { restored: snapshots.find((s) => s.id === body.id), preRestore: snapshot("s-kept", "pre_restore", DEC_11 + 1) };
      case "export_data":
        return {
          destination: `/Users/someone/Downloads/Tasknotes export.${body.format === "json" ? "json" : "md"}`,
          format: body.format, lists: 1, tasks: 2, noteFolders: 0, notes: 3, noteLinks: 0,
          privateNotes: body.includePrivateNotes ? 1 : 0,
        };
      case "adopt_restored_data": return null;
      default: throw new Error(`Unexpected command ${command}`);
    }
  });
});

afterEach(cleanup);

describe("Snapshots and export settings", () => {
  it("lists the Account's Snapshots newest first with their kind, time and size", async () => {
    render(<DataSettings active />);
    const list = await screen.findByRole("list", { name: "Snapshots" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(3);
    expect(rows[0]).toHaveTextContent(when.format(DEC_11));
    expect(rows[0]).toHaveTextContent("Daily");
    expect(rows[0]).toHaveTextContent("48 KB");
    expect(rows[1]).toHaveTextContent("Pre-restore");
    expect(rows[1]).toHaveTextContent("1.3 MB");
    expect(rows[2]).toHaveTextContent("Manual");
    expect(rows[2]).toHaveTextContent("1 KB");
    // Only a Pre-restore one is kept for good.
    expect(rows[1]).toHaveTextContent("Never removed automatically");
    expect(rows[0]).not.toHaveTextContent("Never removed automatically");
    expect(screen.getByRole("heading", { name: "Snapshots and export" })).toBeInTheDocument();
  });

  it("takes a Manual Snapshot on request", async () => {
    const user = userEvent.setup();
    render(<DataSettings active />);
    const list = await screen.findByRole("list", { name: "Snapshots" });
    await user.click(screen.getByRole("button", { name: "Take a Snapshot now" }));
    expect(call).toHaveBeenCalledWith("take_snapshot", undefined);
    await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(4));
    expect(within(list).getAllByRole("listitem")[0]).toHaveTextContent("Manual");
    expect(screen.getByRole("status")).toHaveTextContent("Snapshot taken.");
  });

  it("asks first, names what a restore keeps, and leaves the window to the copy's rebuild", async () => {
    const user = userEvent.setup();
    const finished = vi.spyOn(accountStore, "finishRestore");
    render(<DataSettings active />);
    const list = await screen.findByRole("list", { name: "Snapshots" });
    const manual = within(list).getAllByRole("listitem")[2];
    await user.click(within(manual).getByRole("button", { name: `Restore the Snapshot from ${when.format(DEC_9)}` }));

    // Nothing is replaced until the person confirms.
    expect(call).not.toHaveBeenCalledWith("restore_snapshot", expect.anything());
    const question = screen.getByRole("group", { name: `Restore your Account to the Snapshot from ${when.format(DEC_9)}?` });
    expect(question).toHaveTextContent("on every device");
    expect(question).toHaveTextContent("A Pre-restore Snapshot of what you have now is taken first");
    expect(question).toHaveTextContent("Audit Entries made since");
    expect(question).toHaveTextContent("private since stay private");
    expect(question).toHaveTextContent("Bulk Changes you decided since stay decided");
    await user.click(within(question).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("group", { name: /Restore your Account/ })).toBeNull();

    await user.click(within(manual).getByRole("button", { name: /Restore the Snapshot/ }));
    await user.click(screen.getByRole("button", { name: "Restore" }));
    expect(call).toHaveBeenCalledWith("restore_snapshot", { id: "s-manual" });
    // The window reloads once this Mac's copy has rebuilt, with the notice.
    await waitFor(() => expect(finished).toHaveBeenCalledWith(
      `Your Account was restored to the Snapshot from ${when.format(DEC_9)}. What you had before is kept as a Pre-restore Snapshot.`,
    ));
    finished.mockRestore();
  });

  it("shows a refused restore and keeps the window as it is", async () => {
    const user = userEvent.setup();
    const finished = vi.spyOn(accountStore, "finishRestore");
    call.mockImplementation(async (command) => {
      if (command === "list_snapshots") return snapshots;
      throw "This Snapshot cannot be restored. Your current data was not changed";
    });
    render(<DataSettings active />);
    const list = await screen.findByRole("list", { name: "Snapshots" });
    await user.click(within(within(list).getAllByRole("listitem")[0]).getByRole("button", { name: /Restore/ }));
    await user.click(screen.getByRole("button", { name: "Restore" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("This Snapshot cannot be restored");
    expect(finished).toHaveBeenCalledWith(null);
    finished.mockRestore();
  });

  it("exports without private Notes unless the person includes them", async () => {
    const user = userEvent.setup();
    render(<DataSettings active />);
    const include = await screen.findByRole("checkbox", { name: "Include Notes marked Exclude from AI" });
    expect(include).not.toBeChecked();

    await user.click(screen.getByRole("button", { name: "Export as JSON" }));
    expect(call).toHaveBeenCalledWith("export_data", { format: "json", includePrivateNotes: false });
    expect(await screen.findByRole("status")).toHaveTextContent("Saved to /Users/someone/Downloads/Tasknotes export.json");

    await user.click(include);
    await user.click(screen.getByRole("button", { name: "Export as Markdown" }));
    expect(call).toHaveBeenCalledWith("export_data", { format: "markdown", includePrivateNotes: true });
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("including 1 private Note"));
  });

  it("says so quietly when the Snapshots cannot be read", async () => {
    call.mockImplementation(async () => { throw new Error("Tasknotes is offline"); });
    render(<DataSettings active />);
    expect(await screen.findByText("Snapshots cannot be read right now.")).toBeInTheDocument();
  });

  it("says when there are no Snapshots yet", async () => {
    snapshots = [];
    render(<DataSettings active />);
    expect(await screen.findByText("No Snapshots yet.")).toBeInTheDocument();
  });

  it("does not ask for Snapshots until Settings is shown", () => {
    render(<DataSettings active={false} />);
    expect(call).not.toHaveBeenCalled();
  });
});

describe("after a restore made elsewhere", () => {
  it("accepts the restored data and reloads instead of writing stale state", async () => {
    const reload = vi.fn();
    vi.stubGlobal("location", { ...window.location, reload });
    call.mockImplementation(async (command) => {
      if (command === "adopt_restored_data") return null;
      throw "Tasknotes data was restored from a backup since this was opened; reload Tasknotes to continue";
    });
    await expect(appInvoke("update_task", { input: {} })).rejects.toContain("restored from a backup");
    await waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
    expect(call).toHaveBeenCalledWith("adopt_restored_data");
    vi.unstubAllGlobals();
  });

  it("passes every other answer through unchanged", async () => {
    call.mockImplementation(async () => "ok");
    await expect(appInvoke<string>("list_tasks")).resolves.toBe("ok");
    call.mockImplementation(async () => { throw "Revision conflict"; });
    await expect(appInvoke("update_task")).rejects.toBe("Revision conflict");
    expect(call).not.toHaveBeenCalledWith("adopt_restored_data");
  });
});
