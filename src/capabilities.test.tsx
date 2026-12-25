import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import App from "./App";

// Batch 6, Ticket 03: the desktop-only features sit behind the transport's
// capabilities. A platform without them (the website, Ticket 04) shows none
// of them, and never asks the shell for them.
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("./lib/transport", async (original) => {
  const real = await original<typeof import("./lib/transport")>();
  const none = { pomodoro: false, sound: false, menuBar: false, quickCapture: false, windowPlacement: false, website: true };
  return { ...real, transport: { ...real.transport, capabilities: none } };
});
const call = vi.mocked(invoke);

beforeEach(() => {
  window.localStorage.clear();
  call.mockReset();
  call.mockImplementation(async (command) => {
    if (command === "list_lists" || command === "list_tasks") return { items: [], nextCursor: null };
    return null;
  });
});
afterEach(() => cleanup());

describe("a platform without the desktop's features", () => {
  it("shows no Pomodoro timer, sound, menu bar or Quick Capture", async () => {
    render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    expect(screen.queryByRole("button", { name: /Start focus/ })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(screen.queryByRole("heading", { name: /Sound/ })).toBeNull();
    expect(screen.queryByRole("heading", { name: /Quick Capture$/ })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Pomodoro" })).toBeNull();
    expect(call.mock.calls.map(([command]) => command)).not.toContain("take_quick_capture");
  });

  it("still shows the focus record, to read", async () => {
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Pomodoro" }));
    const page = await screen.findByRole("main", { name: "Pomodoro" });
    expect(await within(page).findByRole("heading", { name: "Focus record" })).toBeVisible();
    expect(within(page).queryByRole("timer")).toBeNull();
    expect(call.mock.calls.map(([command]) => command)).not.toContain("pomodoro_command");
  });

  it("adds a Task with ⌥N, since a browser keeps ⌘N for itself, and says so in Settings", async () => {
    render(<App />);
    const title = await screen.findByRole("textbox", { name: "Task title" });
    await waitFor(() => expect(title).toBeEnabled());
    // ⌥ makes "˜" of the key on a Mac; the key itself still counts.
    fireEvent.keyDown(document.body, { key: "˜", code: "KeyN", altKey: true });
    await waitFor(() => expect(title).toHaveFocus());
    await userEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(screen.getByText("New task").closest("div")).toHaveTextContent(/(⌥|Alt\+)N$/);
  });
});
