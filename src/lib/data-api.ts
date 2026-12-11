import { invoke } from "./invoke";

export type SnapshotKind = "daily" | "manual" | "pre_restore";

/**
 * One of the Account's Snapshots (ADR 0020) as the shell or the website
 * lists it (the core's `snapshot::SnapshotEntry`).
 */
export interface SnapshotEntry {
  id: string;
  kind: SnapshotKind;
  takenAt: number;
  /** As stored; missing where the list does not say. */
  sizeBytes?: number;
}

export interface Restored {
  restored: SnapshotEntry;
  /** Kept just before the restore, never removed automatically. */
  preRestore: SnapshotEntry;
}

export type ExportFormat = "json" | "markdown";

export interface ExportSummary {
  destination: string;
  format: ExportFormat;
  lists: number;
  tasks: number;
  noteFolders: number;
  notes: number;
  noteLinks: number;
  privateNotes: number;
}

export const dataApi = {
  /** In the order the Account keeps them; the section shows the newest first. */
  listSnapshots: () => invoke<SnapshotEntry[]>("list_snapshots"),
  /** A Manual Snapshot; the 10 newest are kept. */
  takeSnapshot: () => invoke<SnapshotEntry>("take_snapshot"),
  /** Keeps a Pre-restore Snapshot, then restores; every Device Copy rebuilds. */
  restoreSnapshot: (id: string) => invoke<Restored>("restore_snapshot", { id }),
  /** Written to the Downloads folder under a new name; never overwrites. */
  exportData: (format: ExportFormat, includePrivateNotes: boolean) =>
    invoke<ExportSummary>("export_data", { format, includePrivateNotes }),
};
