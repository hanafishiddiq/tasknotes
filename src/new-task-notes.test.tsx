import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import type { Task } from "./lib/task-api";
import App from "./App";

/**
 * A new Task's notes (batch 5, Ticket 04): the composer's notes are the open
 * Task's notes editor, so they take pasted, dropped or chosen images before
 * the Task exists. Each image waits in the app under a key of its own until
 * Add task writes the Task and its images together. ⌘↩ anywhere in the
 * composer adds the Task; ↩ in the notes is a new line. Synthetic data only.
 */
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);
const KEY = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
const STORED = "99999999-8888-4777-8666-555555555555";

let saved: Task[];
let staged: { mediaType: string; bytes: number[] }[];
let creates: Record<string, unknown>[];
/** While set, staging an image waits for the test to let it finish. */
let holdStage: Promise<void> | null;
let refuseStage: string | null;
let refuseCreate: string | null;

function newTask(input: { title: string; description: string }): Task {
  return {
    id: "new-1", title: input.title.trim(),
    description: input.description.split(KEY).join(STORED),
    status: "ready", priority: "medium", difficulty: null, wontDo: false, progress: 0, nextStep: "",
    listId: null, dueDate: null, tags: [], revision: 1, createdAt: 200, updatedAt: 200,
  };
}

beforeEach(() => {
  window.localStorage.clear();
  saved = [];
  staged = [];
  creates = [];
  holdStage = null;
  refuseStage = null;
  refuseCreate = null;
  URL.createObjectURL = vi.fn(() => "blob:synthetic-draft");
  URL.revokeObjectURL = vi.fn();
  if (!("DragEvent" in globalThis)) vi.stubGlobal("DragEvent", class DragEvent extends Event {});
  if (!("ClipboardEvent" in globalThis)) vi.stubGlobal("ClipboardEvent", class ClipboardEvent extends Event {});
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (command, args, options) => {
    switch (command) {
      case "list_lists": return { items: [], nextCursor: null };
      case "list_tasks": return { items: [...saved], nextCursor: null };
      case "stage_task_image": {
        if (holdStage) await holdStage;
        if (refuseStage) throw refuseStage;
        const headers = (options as { headers: Record<string, string> }).headers;
        staged.push({ mediaType: headers["media-type"], bytes: [...(args as Uint8Array)] });
        return KEY;
      }
      case "create_task": {
        const body = args as Record<string, unknown>;
        creates.push(body);
        if (refuseCreate) throw refuseCreate;
        const created = newTask(body.input as { title: string; description: string });
        saved = [created, ...saved];
        return created;
      }
      case "read_task_image": return PNG.buffer;
      case "list_subtasks": return [];
      case "list_task_notes": case "list_progress_entries": case "list_removed":
        return { items: [], nextCursor: null };
      default: return null;
    }
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

/** A paste carrying `files`, as WebKit sends one. */
function paste(target: HTMLElement, files: File[]) {
  const event = new ClipboardEvent("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", {
    value: { files, items: [], types: ["Files"], getData: () => "" },
  });
  fireEvent(target, event);
}

const notesField = () => screen.getByRole("textbox", { name: "Description (optional)" });
const addButton = () => screen.getByRole("button", { name: /Add task|Adding/ });

async function start(title: string) {
  const user = userEvent.setup();
  render(<App />);
  await screen.findByText("Your list is clear");
  await user.type(screen.getByRole("textbox", { name: "Task title" }), title);
  return user;
}

describe("a new Task's notes", () => {
  it("are the open Task's notes editor, and plain notes add as before", async () => {
    const user = await start("Synthetic plain");
    const notes = notesField();
    expect(notes).toHaveAttribute("contenteditable", "true");
    expect(screen.getByRole("button", { name: "Add image" })).toBeInTheDocument();
    await user.type(notes, "Gather sources");
    await user.click(addButton());
    await waitFor(() => expect(creates).toEqual([{ input: { title: "Synthetic plain", description: "Gather sources" } }]));
    // The composer starts empty again.
    await waitFor(() => expect(screen.getByRole("textbox", { name: "Task title" })).toHaveValue(""));
    expect(screen.queryByRole("textbox", { name: "Description (optional)" })).toBeNull();
  });

  it("show a pasted image before the Task exists, and Add task writes them together", async () => {
    const user = await start("Synthetic receipt");
    const notes = notesField();
    notes.focus();
    paste(notes, [new File([PNG], "receipt.png", { type: "image/png" })]);
    await waitFor(() => expect(staged).toEqual([{ mediaType: "image/png", bytes: [...PNG] }]));
    const image = await within(notes).findByRole("img", { name: "Image" });
    expect(image).toHaveAttribute("src", "blob:synthetic-draft");
    // Nothing is written as a Task yet.
    expect(creates).toEqual([]);

    await user.click(addButton());
    await waitFor(() => expect(creates).toHaveLength(1));
    expect(creates[0]).toEqual({
      input: { title: "Synthetic receipt", description: `![image](tasknotes-image:${KEY})` },
      draftImages: [KEY],
    });
    // The new Task opens with its stored image drawn.
    await user.click(await screen.findByRole("button", { name: "Open Synthetic receipt" }));
    const opened = await screen.findByRole("textbox", { name: "Edit description" });
    expect(await within(opened).findByRole("img", { name: "Image" })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith("read_task_image", { id: STORED });
  });

  it("say why an image is refused and keep it out of the notes", async () => {
    refuseStage = "Images must be PNG, JPEG, GIF or WebP, up to 10 MB";
    await start("Synthetic refused");
    const notes = notesField();
    notes.focus();
    paste(notes, [new File([PNG], "fake.png", { type: "image/png" })]);
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't add the image");
    expect(within(notes).queryByRole("img", { name: "Image" })).toBeNull();
  });

  it("wait for an image still on its way before the Task can be added", async () => {
    let finish!: () => void;
    holdStage = new Promise<void>((done) => { finish = done; });
    await start("Synthetic waiting");
    const notes = notesField();
    notes.focus();
    paste(notes, [new File([PNG], "slow.png", { type: "image/png" })]);
    await waitFor(() => expect(addButton()).toBeDisabled());
    fireEvent.keyDown(notes, { key: "Enter", metaKey: true });
    expect(creates).toEqual([]);
    finish();
    await waitFor(() => expect(addButton()).toBeEnabled());
  });

  it("keep the draft, images and all, when the Task is refused, and add it on retry", async () => {
    refuseCreate = "Synthetic refusal";
    const user = await start("Synthetic retry");
    const notes = notesField();
    notes.focus();
    paste(notes, [new File([PNG], "keep.png", { type: "image/png" })]);
    await within(notes).findByRole("img", { name: "Image" });
    await user.click(addButton());
    await waitFor(() => expect(creates).toHaveLength(1));
    expect(await screen.findByText(/Synthetic refusal/)).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Task title" })).toHaveValue("Synthetic retry");
    expect(within(notesField()).getByRole("img", { name: "Image" })).toBeInTheDocument();

    refuseCreate = null;
    await user.click(addButton());
    await waitFor(() => expect(creates).toHaveLength(2));
    expect(creates[1]).toEqual(creates[0]);
    expect(staged).toHaveLength(1);
  });
});

describe("the draft while images are on their way", () => {
  it("stays open for an image still on its way, even when the title is cleared", async () => {
    let finish!: () => void;
    holdStage = new Promise<void>((done) => { finish = done; });
    const user = await start("Synthetic slow");
    const notes = notesField();
    notes.focus();
    paste(notes, [new File([PNG], "slow.png", { type: "image/png" })]);
    await waitFor(() => expect(staged).toEqual([]));
    await user.clear(screen.getByRole("textbox", { name: "Task title" }));
    finish();
    expect(await within(notesField()).findByRole("img", { name: "Image" })).toBeInTheDocument();
  });

  it("dims Add image while the draft is being added", async () => {
    let release!: () => void;
    const held = new Promise<void>((done) => { release = done; });
    const user = await start("Synthetic busy");
    const fake = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command, args, options) => {
      if (command === "create_task") await held;
      return fake(command, args, options);
    });
    await user.click(addButton());
    await waitFor(() => expect(screen.getByRole("button", { name: "Add image" })).toBeDisabled());
    release();
    await waitFor(() => expect(creates).toHaveLength(1));
  });
});

describe("⌘↩ in the composer", () => {
  it("is announced on Add task, as on an open Task's Save", async () => {
    await start("Synthetic announced");
    expect(addButton()).toHaveAttribute("aria-keyshortcuts", "Meta+Enter");
    expect(addButton()).toHaveAccessibleDescription("Command Return");
  });

  it("adds the Task from the title", async () => {
    const user = await start("Synthetic from title");
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    await waitFor(() => expect(creates).toHaveLength(1));
  });

  it("adds the Task from the notes, while ↩ there is a new line", async () => {
    const user = await start("Synthetic from notes");
    await user.type(notesField(), "First line{Enter}Second line");
    expect(creates).toEqual([]);
    await user.type(notesField(), "{Meta>}{Enter}{/Meta}", { skipClick: true });
    await waitFor(() => expect(creates).toHaveLength(1));
    expect((creates[0].input as { description: string }).description).toBe("First line\n\nSecond line");
  });

  it("does nothing without a title", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByText("Your list is clear");
    screen.getByRole("textbox", { name: "Task title" }).focus();
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    expect(creates).toEqual([]);
  });
});
