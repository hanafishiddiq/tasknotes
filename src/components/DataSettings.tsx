import { useEffect, useRef, useState } from "react";
import { dataApi, type ExportFormat, type ExportSummary, type SnapshotEntry, type SnapshotKind } from "../lib/data-api";
import { transport } from "../lib/transport";
import { accountStore } from "../lib/account-api";
import { errorMessage } from "../lib/error-message";

interface DataSettingsProps {
  /** Settings is on screen; the Snapshots are read each time it opens. */
  active: boolean;
}

type Loading = { kind: "loading" } | { kind: "unreadable" } | { kind: "ready"; snapshots: SnapshotEntry[] };

const KIND_LABELS: Record<SnapshotKind, string> = {
  daily: "Daily",
  manual: "Manual",
  pre_restore: "Pre-restore",
};

const when = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const oneDecimal = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 });

/** Newest first; one moment's ties by id, as the Worker names them. */
function newestFirst(snapshots: SnapshotEntry[]): SnapshotEntry[] {
  return [...snapshots].sort((a, b) => b.takenAt - a.takenAt || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0));
}

/** A size as Finder shows one: kilobytes and megabytes of 1,000. */
export function sizeText(bytes: number): string {
  if (bytes < 1_000_000) return `${Math.max(1, Math.round(bytes / 1_000))} KB`;
  return `${oneDecimal.format(bytes / 1_000_000)} MB`;
}

/**
 * The Account's Snapshots, restore and export (batch 6, Ticket 08; ADR
 * 0020). The Worker takes, keeps and restores Snapshots under the core's
 * rules; this section only shows and asks. It reaches them through the
 * transport seam, so the website shows the same (Ticket 04).
 */
export default function DataSettings({ active }: DataSettingsProps) {
  const [loading, setLoading] = useState<Loading>({ kind: "loading" });
  const [confirming, setConfirming] = useState<SnapshotEntry | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [includePrivate, setIncludePrivate] = useState(false);
  const [restored, setRestored] = useState(false);
  const cancelRestore = useRef<HTMLButtonElement>(null);
  // The Restore… button that asked; focus goes back there once the question closes.
  const askedBy = useRef<HTMLButtonElement | null>(null);

  // The question sits below the list: take the keyboard to it, on the answer that changes nothing.
  useEffect(() => {
    if (confirming) cancelRestore.current?.focus();
  }, [confirming]);

  useEffect(() => {
    if (confirming || busy) return;
    askedBy.current?.focus();
    askedBy.current = null;
  }, [confirming, busy]);

  // Read each time Settings opens: other devices and the day's first change take Snapshots too.
  useEffect(() => {
    if (!active) return;
    let live = true;
    dataApi.listSnapshots()
      .then((snapshots) => {
        if (live) {
          setLoading(Array.isArray(snapshots) ? { kind: "ready", snapshots: newestFirst(snapshots) } : { kind: "unreadable" });
        }
      })
      .catch(() => { if (live) setLoading((now) => (now.kind === "ready" ? now : { kind: "unreadable" })); });
    return () => { live = false; };
  }, [active]);

  async function act<T>(request: () => Promise<T>): Promise<T | null> {
    setError(null);
    setMessage(null);
    setBusy(true);
    try {
      return await request();
    } catch (reason) {
      setError(errorMessage(reason));
      return null;
    } finally {
      setBusy(false);
    }
  }

  async function takeSnapshot() {
    if (await act(dataApi.takeSnapshot)) {
      setMessage("Snapshot taken.");
      const snapshots = await dataApi.listSnapshots().catch(() => null);
      if (Array.isArray(snapshots)) setLoading({ kind: "ready", snapshots: newestFirst(snapshots) });
    }
  }

  async function restore(snapshot: SnapshotEntry) {
    setConfirming(null);
    accountStore.beginRestore();
    const outcome = await act(() => dataApi.restoreSnapshot(snapshot.id));
    if (!outcome) {
      accountStore.finishRestore(null);
      return;
    }
    // The window reloads once this Mac's copy has rebuilt, back in Settings.
    setRestored(true);
    setMessage("Restored. Your Tasks and Notes are being read again from your Account…");
    accountStore.finishRestore(
      `Your Account was restored to the Snapshot from ${when.format(snapshot.takenAt)}. ` +
      "What you had before is kept as a Pre-restore Snapshot.",
    );
  }

  async function exportAs(format: ExportFormat) {
    const summary = await act(() => dataApi.exportData(format, includePrivate));
    if (summary) setMessage(exportedText(summary));
  }

  const idle = !busy && !restored;
  return (
    <section className="settings-section" aria-labelledby="settings-data">
      <h2 className="settings-heading" id="settings-data">Snapshots and export</h2>
      {loading.kind === "unreadable" && (
        <p className="settings-hint">Snapshots cannot be read right now.</p>
      )}
      {loading.kind === "ready" && (
        <>
          <p className="settings-hint">
            Your Account keeps a Snapshot each day it changes: the last 7 days, 4 weeks and 3 months.
            The 10 newest you take are kept, and the one taken before each restore is never removed
            automatically.
          </p>
          <ul className="settings-backups" aria-label="Snapshots">
            {loading.snapshots.map((snapshot) => (
              <li key={snapshot.id} className="settings-backup">
                <span>
                  {when.format(snapshot.takenAt)}
                  {snapshot.kind === "pre_restore" && (
                    <span className="settings-backup-kind settings-backup-note">Never removed automatically</span>
                  )}
                </span>
                <span className="settings-backup-kind">{KIND_LABELS[snapshot.kind]}</span>
                <span className="settings-backup-kind">
                  {snapshot.sizeBytes === undefined ? "" : sizeText(snapshot.sizeBytes)}
                </span>
                <button type="button" className="button button-small" disabled={!idle}
                  aria-label={`Restore the Snapshot from ${when.format(snapshot.takenAt)}`}
                  onClick={(event) => { askedBy.current = event.currentTarget; setConfirming(snapshot); }}>
                  Restore…
                </button>
              </li>
            ))}
          </ul>
          {loading.snapshots.length === 0 && <p className="settings-hint">No Snapshots yet.</p>}
          {confirming && (
            <div className="settings-confirm" role="group"
              aria-label={`Restore your Account to the Snapshot from ${when.format(confirming.takenAt)}?`}>
              <p className="settings-hint">
                Restore your Account to the Snapshot from {when.format(confirming.takenAt)}? Your Tasks,
                Lists and Notes go back to how they were then, on every device.
              </p>
              <p className="settings-hint">
                A Pre-restore Snapshot of what you have now is taken first. The Audit Entries made since
                stay in the history, Notes made private since stay private, and Bulk Changes you decided
                since stay decided.
              </p>
              <div className="settings-shortcut-row">
                <button type="button" className="button button-small button-primary" disabled={!idle}
                  onClick={() => restore(confirming)}>
                  Restore
                </button>
                <button ref={cancelRestore} type="button" className="button button-small"
                  onClick={() => setConfirming(null)}>
                  Cancel
                </button>
              </div>
            </div>
          )}
          <div className="settings-shortcut-row">
            <button type="button" className="button button-small" disabled={!idle} onClick={takeSnapshot}>
              Take a Snapshot now
            </button>
          </div>
        </>
      )}

      <label className="settings-choice">
        <input type="checkbox" checked={includePrivate}
          onChange={(event) => setIncludePrivate(event.target.checked)} />
        <span>Include Notes marked Exclude from AI</span>
      </label>
      <div className="settings-shortcut-row">
        <button type="button" className="button button-small" disabled={!idle} onClick={() => exportAs("json")}>
          Export as JSON
        </button>
        <button type="button" className="button button-small" disabled={!idle} onClick={() => exportAs("markdown")}>
          Export as Markdown
        </button>
      </div>
      <p className="settings-hint">
        {transport.capabilities.website ? "Exports are downloaded by your browser." : "Exports go to your Downloads folder."} Items in Removed are included and labeled.
      </p>
      {message && <p className="settings-hint" role="status">{message}</p>}
      {error && <p className="settings-hint settings-hint--error" role="alert">{error}</p>}
    </section>
  );
}

function exportedText(summary: ExportSummary): string {
  const privateNotes = summary.privateNotes > 0
    ? `, including ${summary.privateNotes} private Note${summary.privateNotes === 1 ? "" : "s"}`
    : "";
  return `Saved to ${summary.destination}${privateNotes}.`;
}
