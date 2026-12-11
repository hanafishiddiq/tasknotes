import type { SnapshotEntry } from "../lib/data-api";
import type { PendingBulkRequest } from "../lib/approval-api";
import type { LinkedNote, LinkedTask } from "../lib/link-api";
import type { RemovedItem } from "../lib/removed-api";
import type { NotificationPermission, PomodoroDay, PomodoroView } from "../lib/pomodoro-api";
import type { Subtask } from "../lib/subtask-api";
import type { QuickCaptureStatus, ShellView } from "../lib/shell-api";
import type { ProgressEntry, Task, TaskList } from "../lib/task-api";
import { NoteBackend } from "./note-backend";
import { countUnfinished } from "./unfinished-counts";

const DAY = 86_400_000;
/** A fixed instant, so no fixture depends on when the test runs. */
export const FIXTURE_NOW = Date.UTC(2026, 9, 26, 9, 15);

export function fixtureTask(id: string, fields: Partial<Task> = {}): Task {
  return {
    id, title: `Synthetic task ${id}`, description: "", status: "ready", priority: "medium", difficulty: null, wontDo: false,
    progress: 0, nextStep: "", revision: 1, createdAt: FIXTURE_NOW, updatedAt: FIXTURE_NOW,
    listId: null, dueDate: null, tags: [], ...fields,
  };
}

export function fixtureList(id: string, name: string): TaskList {
  return { id, name, revision: 1, createdAt: FIXTURE_NOW, updatedAt: FIXTURE_NOW, removed: false };
}

/** Every look a closed row can take: all statuses, Won't Do, priorities, difficulties, deadlines and tag counts. */
export function everyRowKind(): Task[] {
  return [
    fixtureTask("a", { title: "Synthetic draft", status: "in_progress", progress: 40, nextStep: "Write the outline", priority: "very_high", dueDate: "2020-01-01", tags: ["alpha", "beta", "gamma", "delta"] }),
    fixtureTask("b", { title: "Synthetic review", status: "in_progress", progress: 10, description: "Longer context", priority: "high", difficulty: "very_hard", dueDate: "2999-01-01", tags: ["alpha"] }),
    fixtureTask("c", { title: "Synthetic errand", priority: "low", difficulty: "very_easy" }),
    fixtureTask("d", { title: "Synthetic filing", priority: "very_low" }),
    fixtureTask("e", { title: "Synthetic archive", status: "completed", progress: 100 }),
    fixtureTask("f", { title: "Synthetic shelved", status: "completed", progress: 20, wontDo: true }),
  ];
}

export function fixtureRequest(id: string, fields: Partial<PendingBulkRequest> = {}): PendingBulkRequest {
  return {
    request: {
      id, action: { action: "remove_tasks" }, count: 2, requestedBy: "mcp", createdAt: FIXTURE_NOW,
      expiresAt: FIXTURE_NOW + DAY, status: "pending", decidedAt: null,
    },
    stale: false, target: null, total: 2,
    items: [
      { kind: "task", id: "a", title: "Synthetic draft", excludedFromAi: false },
      { kind: "note", id: "n", title: "Synthetic private note", excludedFromAi: true },
    ],
    ...fields,
  };
}

export function fixtureSnapshot(id: string, kind: SnapshotEntry["kind"], takenAt = FIXTURE_NOW): SnapshotEntry {
  return { id, kind, takenAt, sizeBytes: 48_213 };
}

/** Markdown holding every block the Note editor styles. */
export const RICH_NOTE = [
  "# Synthetic heading", "", "## Synthetic subheading", "", "Plain text with **bold**, *italic*, ~~struck~~, `code` and a [link](https://example.com/).",
  "", "- First bullet", "- Second bullet", "", "1. First number", "2. Second number", "", "> A synthetic quote", "",
  "```", "const synthetic = true;", "```",
].join("\n");

/**
 * The whole app's far side of the Tauri seam, in memory, for accessibility
 * checks that show every view with synthetic data. It mimics only what a window
 * observes; the rules are the core's and are tested in Rust. Anything it does
 * not know throws, so a view asking for something new fails loudly.
 */
export class World {
  notes = new NoteBackend();
  tasks: Task[] = [];
  private removedTasks: Task[] = [];
  /** Set to make the Task list say another page follows. */
  taskNextCursor: string | null = null;
  lists: TaskList[] = [];
  removed: RemovedItem[] = [];
  /** The Pomodoro history's days, newest first, as the core would count them. */
  pomodoroDays: PomodoroDay[] = [];
  /** The shell's timer, in the scenes that show it; elsewhere there is none. */
  pomodoroView: PomodoroView | null = null;
  notificationPermission: NotificationPermission = "allowed";
  /** Each Task's checklist (batch 4), in order; the core's rules are not repeated here. */
  subtasks: Subtask[] = [];
  /** Images in Tasks' notes, by id: their bytes. */
  taskImages = new Map<string, ArrayBuffer>();
  pending: PendingBulkRequest[] = [];
  snapshots: SnapshotEntry[] = [
    fixtureSnapshot("daily", "daily"),
    fixtureSnapshot("manual", "manual", FIXTURE_NOW - DAY),
    fixtureSnapshot("pre-restore", "pre_restore", FIXTURE_NOW - 2 * DAY),
  ];
  history: ProgressEntry[] = [];
  notesOfTask: LinkedNote[] = [];
  tasksOfNote: LinkedTask[] = [];
  launchNotice: string | null = null;
  shell: ShellView = {
    keepInMenuBar: false, trayPlace: "menu bar", closeHint: "Synthetic hint: closing quits.",
    quickCaptureEnabled: false, quickCapture: { state: "off" }, rememberedLabel: null, settingsUnreadable: false,
  };
  /** What the shell answers to the next set_quick_capture. */
  nextCapture: QuickCaptureStatus = { state: "active", label: "⌃⌥Space" };
  /** The shell's queued Quick Capture, collected by the page when it is told. */
  pendingCapture = false;
  /** Commands that answer with this refusal, as the core would. */
  refuse = new Map<string, string>();
  private clock = FIXTURE_NOW;

  /** A Task as the core lists it, with its checklist counted. */
  private counted(task: Task): Task {
    const mine = this.subtasks.filter((item) => item.taskId === task.id && !item.removed);
    return { ...task, subtasksDone: mine.filter((item) => item.done).length, subtasksTotal: mine.length };
  }

  handle(command: string, args: Record<string, any>): unknown {
    const refusal = this.refuse.get(command);
    if (refusal) throw refusal;
    switch (command) {
      case "list_lists": return { items: this.lists.map((list) => ({ ...list })), nextCursor: null };
      case "unfinished_counts": return countUnfinished(this.tasks, this.lists);
      case "list_tasks": return { items: this.matchingTasks(args).map((task) => this.counted(task)), nextCursor: args.cursor ? null : this.taskNextCursor };
      case "read_task_image": {
        const bytes = this.taskImages.get(args.id);
        if (!bytes) throw new Error("Image not found");
        return bytes;
      }
      case "add_task_image": {
        const id = `image-${++this.clock}`;
        const bytes = args as unknown as Uint8Array;
        this.taskImages.set(id, bytes.slice().buffer);
        return { id, taskId: "", mediaType: "image/png", size: bytes.length, createdAt: FIXTURE_NOW };
      }
      case "show_task_in": case "hide_task_from": {
        const task = this.tasks.find((each) => each.id === args.input.id)!;
        const others = (task.alsoIn ?? []).filter((id) => id !== args.input.listId);
        task.alsoIn = command === "show_task_in" ? [...others, args.input.listId] : others;
        task.revision += 1;
        return this.counted(task);
      }
      case "list_subtasks": return structuredClone(this.subtasks.filter((item) => item.taskId === args.taskId && !item.removed));
      case "add_subtask": {
        const added: Subtask = { id: `sub-${++this.clock}`, taskId: args.input.taskId, text: args.input.text.trim(), done: false,
          removed: false, revision: 1, createdAt: FIXTURE_NOW, updatedAt: FIXTURE_NOW };
        this.subtasks.push(added);
        return structuredClone(added);
      }
      case "update_subtask": case "move_subtask": case "remove_subtask": case "restore_subtask": {
        const id = args.input?.id ?? args.id;
        const item = this.subtasks.find((each) => each.id === id)!;
        if (args.input?.text !== undefined) item.text = args.input.text;
        if (args.input?.done !== undefined) item.done = args.input.done;
        if (command === "remove_subtask") item.removed = true;
        if (command === "restore_subtask") item.removed = false;
        if (command === "move_subtask") {
          const rest = this.subtasks.filter((each) => each !== item);
          const mine = rest.filter((each) => each.taskId === item.taskId && !each.removed);
          const before = mine[args.input.index];
          rest.splice(before ? rest.indexOf(before) : rest.length, 0, item);
          this.subtasks = rest;
        }
        item.revision += 1;
        return structuredClone(item);
      }
      case "count_tasks": return this.matchingTasks(args).length;
      case "create_task": {
        const created = fixtureTask(`new-${++this.clock}`, { title: args.input.title, description: args.input.description });
        this.tasks.push(created);
        return created;
      }
      case "update_task":
      case "change_task":
      case "record_progress":
      case "update_task_details": {
        const found = this.tasks.find((task) => task.id === args.input.id)!;
        const { id: _id, expectedRevision: _revision, note: _note, ...fields } = args.input;
        Object.assign(found, fields, { revision: found.revision + 1 });
        return { ...found };
      }
      case "set_task_removed": {
        const found = [...this.tasks, ...this.removedTasks].find((task) => task.id === args.input.id)!;
        found.revision++;
        if (args.input.removed) {
          this.tasks = this.tasks.filter((task) => task !== found);
          this.removedTasks.push(found);
          this.removed.push({ kind: "task", id: found.id, title: found.title, revision: found.revision, removedAt: ++this.clock, inRemovedContainer: false });
        } else {
          this.tasks.push(found);
          this.removedTasks = this.removedTasks.filter((task) => task !== found);
          this.removed = this.removed.filter((item) => item.id !== found.id);
        }
        return { ...found };
      }
      case "set_list_removed": {
        const found = this.lists.find((list) => list.id === args.input.id)!;
        Object.assign(found, { removed: args.input.removed, revision: found.revision + 1 });
        return { ...found };
      }
      case "rename_list": {
        const found = this.lists.find((list) => list.id === args.input.id)!;
        Object.assign(found, { name: args.input.name, revision: found.revision + 1 });
        return { ...found };
      }
      case "list_progress_entries": return { items: this.history, nextCursor: null };
      case "list_task_notes": return { items: this.notesOfTask, nextCursor: null };
      case "list_note_tasks": return { items: this.tasksOfNote, nextCursor: null };
      case "list_removed": {
        const words = String(args.text ?? "").toLowerCase().split(/\W+/).filter(Boolean);
        const items = this.removed.filter((item) => words.every((word) => item.title.toLowerCase().includes(word)));
        return { items, nextCursor: null };
      }
      case "pomodoro_history": return { items: structuredClone(this.pomodoroDays), nextCursor: null };
      case "pomodoro_totals": return {
        finishedSessions: this.pomodoroDays.reduce((sum, day) => sum + day.finishedSessions, 0),
        focusMinutes: this.pomodoroDays.reduce((sum, day) => sum + day.focusMinutes, 0),
      };
      case "notification_permission":
      case "turn_on_notifications": return this.notificationPermission;
      case "pomodoro_state":
        if (!this.pomodoroView) throw new Error("Command pomodoro_state not found");
        return structuredClone(this.pomodoroView);
      case "count_pending_bulk_requests": return this.pending.length;
      case "list_pending_bulk_requests": return this.pending.map((item) => structuredClone(item));
      case "approve_bulk_request":
      case "decline_bulk_request": {
        const found = this.pending.find((item) => item.request.id === args.id)!;
        this.pending = this.pending.filter((item) => item !== found);
        return found.request;
      }
      case "get_shell_settings": return { ...this.shell };
      case "set_keep_in_menu_bar":
        this.shell = { ...this.shell, keepInMenuBar: args.enabled };
        return { ...this.shell };
      case "set_quick_capture": {
        const status: QuickCaptureStatus = args.input.enabled ? this.nextCapture : { state: "off" };
        this.shell = {
          ...this.shell, quickCapture: status, quickCaptureEnabled: status.state === "active",
          rememberedLabel: status.state === "active" ? status.label : this.shell.rememberedLabel,
        };
        return { ...this.shell };
      }
      case "take_quick_capture": {
        const pending = this.pendingCapture;
        this.pendingCapture = false;
        return pending;
      }
      case "take_launch_notice": {
        const notice = this.launchNotice;
        this.launchNotice = null;
        return notice;
      }
      case "list_snapshots": return this.snapshots.map((snapshot) => ({ ...snapshot }));
      case "take_snapshot": return this.snapshots[0];
      case "export_data":
        return {
          destination: "/Users/someone/Downloads/Tasknotes export.json", format: args.format, lists: 1, tasks: 2,
          noteFolders: 0, notes: 3, noteLinks: 0, privateNotes: args.includePrivateNotes ? 1 : 0,
        };
      case "quit_ready": return null;
      default: return this.notes.handle(command, args);
    }
  }

  private matchingTasks(args: Record<string, any>): Task[] {
    return this.tasks
      .filter((task) => !args.taskId || task.id === args.taskId)
      .filter((task) => args.view?.kind !== "list" || task.listId === args.view.listId
        || (task.alsoIn ?? []).includes(args.view.listId))
      .filter((task) => args.view?.kind !== "inbox" || task.listId === null)
      .filter((task) => !args.status || task.status === args.status)
      .filter((task) => !args.priority || task.priority === args.priority)
      .filter((task) => !args.tag || task.tags.includes(String(args.tag)))
      .filter((task) => !args.text || task.title.toLowerCase().includes(String(args.text).toLowerCase()))
      .filter((task) => !args.hideCompleted || task.status !== "completed")
      .map((task) => ({ ...task }));
  }
}
