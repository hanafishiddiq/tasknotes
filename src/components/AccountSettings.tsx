import { useEffect, useState } from "react";
import {
  accountApi, accountStore, offlineText, useAccount, type AgentKey, type Counts, type MoveReport,
  type OverwrittenVersion,
} from "../lib/account-api";
import { transport } from "../lib/transport";
import { errorMessage } from "../lib/error-message";

/** Where the person signs out. */
const { website } = transport.capabilities;
const HERE = website ? "this browser" : "this Mac";

const when = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

/** The tables as the person knows them, in the order the counts show. */
const TABLE_LABELS: [string, string][] = [
  ["tasks", "Tasks"],
  ["lists", "Lists"],
  ["task_list_links", "Tasks in Lists"],
  ["task_subtasks", "Subtasks"],
  ["progress_entries", "Progress entries"],
  ["tags", "Tags"],
  ["task_tags", "Tags on Tasks"],
  ["notes", "Notes"],
  ["note_folders", "Note Folders"],
  ["task_note_links", "Links between Tasks and Notes"],
  ["task_images", "Images"],
  ["images", "Image files"],
  ["pomodoro_sessions", "Pomodoro Sessions"],
  ["view_sorts", "View sorts"],
  ["bulk_requests", "Bulk Changes"],
  ["audit_entries", "History entries"],
  ["retired_revisions", "Retired revisions"],
];

function labelOf(table: string): string {
  return TABLE_LABELS.find(([name]) => name === table)?.[1] ?? table;
}

function ordered(counts: Counts): string[] {
  const known = TABLE_LABELS.map(([name]) => name).filter((name) => name in counts);
  return [...known, ...Object.keys(counts).filter((name) => !known.includes(name))];
}

/**
 * The Account in Settings (batch 6, Ticket 03): who is signed in, the
 * display name, Agent Keys, the values edits made elsewhere replaced
 * (Overwritten, Ticket 07), the one-time move of the data from before
 * Accounts, and signing out. Nothing without an Account.
 */
export default function AccountSettings({ active }: { active: boolean }) {
  const { state } = useAccount();
  if (!state?.signedIn || !state.account) return null;
  return (
    <>
      <AccountSection active={active} />
      <Overwritten active={active} />
      <AgentKeys active={active} />
      {(state.canMove || state.moved) && <MoveData />}
    </>
  );
}

function AccountSection({ active }: { active: boolean }) {
  const { state } = useAccount();
  const account = state?.account;
  const [name, setName] = useState(account?.display_name ?? "");
  const [saved, setSaved] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (active) setName(account?.display_name ?? "");
  }, [active, account?.display_name]);

  if (!state || !account) return null;
  const pending = state.status?.pending ?? 0;

  async function saveName() {
    setError(null);
    setSaved(false);
    try {
      const next = await accountApi.setDisplayName(name);
      accountStore.setState({ ...state!, account: next });
      setSaved(true);
    } catch (reason) {
      setError(errorMessage(reason));
    }
  }

  async function signOut() {
    setBusy(true);
    setError(null);
    try {
      accountStore.setState(await accountApi.signOut());
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="settings-section" aria-labelledby="settings-account">
      <h2 className="settings-heading" id="settings-account">Account</h2>
      <p className="settings-hint">Signed in as {account.email}.</p>
      <form className="settings-shortcut-row" onSubmit={(event) => { event.preventDefault(); void saveName(); }}>
        <label className="settings-field">
          <span>Display name</span>
          <input type="text" value={name} maxLength={60}
            onChange={(event) => { setName(event.target.value); setSaved(false); }} />
        </label>
        <button type="submit" className="button button-small" disabled={!name.trim() || name === account.display_name}>
          Save
        </button>
      </form>
      {saved && <p className="settings-hint" role="status">Display name saved.</p>}
      {state.status?.offline && (
        <p className="settings-hint">{offlineText(state.status)}</p>
      )}
      {confirming ? (
        <div className="settings-confirm" role="group" aria-label={`Sign out of ${HERE}?`}>
          <p className="settings-hint">
            {pending > 0 && state.status?.kept === false
              ? `Sign out of ${HERE}? ${pending} change${pending === 1 ? " is" : "s are"} not yet sent and will be lost: this browser cannot keep ${pending === 1 ? "it" : "them"}.`
              : pending > 0
              ? `Sign out of ${HERE}? ${pending} change${pending === 1 ? "" : "s"} not yet sent stay${pending === 1 ? "s" : ""} ${website ? "in" : "on"} ${HERE} and ${pending === 1 ? "is" : "are"} sent when you sign in to this Account again.`
              : `Sign out of ${HERE}? Its copy of your Account is removed.`}
            {" "}Your Account online keeps everything else.
          </p>
          <div className="settings-shortcut-row">
            <button type="button" className="button button-small button-primary" disabled={busy} onClick={signOut}>
              Sign out
            </button>
            <button type="button" className="button button-small" onClick={() => setConfirming(false)}>
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <div className="settings-shortcut-row">
          <button type="button" className="button button-small" onClick={() => setConfirming(true)}>
            Sign out…
          </button>
        </div>
      )}
      {error && <p className="settings-hint settings-hint--error" role="alert">{error}</p>}
    </section>
  );
}

/** What each field is called in Settings › Overwritten. */
const FIELD_LABELS: Record<string, string> = {
  title: "Title", description: "Notes", status: "Status", priority: "Priority",
  difficulty: "Difficulty", nextStep: "Next Step", listId: "List", dueDate: "Deadline",
  removed: "Removed", markdown: "Text", folderId: "Folder", pinned: "Pinned",
  private: "Exclude from AI", name: "Name", parentId: "Place", icon: "Icon", color: "Colour",
  text: "Text", done: "Done", linked: "Link", new: "A change made before a Restore",
};

const KIND_LABELS: Record<string, string> = {
  task: "Task", note: "Note", list: "List", note_folder: "Note Folder", subtask: "Subtask",
  link: "Link", also_in: "Task", new: "",
};

/** The value as the person wrote it, short. */
function shownValue(version: OverwrittenVersion): string {
  const value = version.value as Record<string, unknown> | null;
  if (version.field === "new" && value && typeof value === "object") {
    const args = (value.args ?? {}) as Record<string, unknown>;
    const said = args.title ?? args.name ?? args.markdown ?? args.text;
    return typeof said === "string" ? said : "";
  }
  if (value && typeof value === "object") {
    const parts = Object.values(value).filter((part) => part !== null && part !== "");
    const first = parts.find((part) => typeof part === "string") ?? parts[0];
    if (first === undefined) return "(empty)";
    if (typeof first === "boolean" || first === 0 || first === 1) {
      return first === true || first === 1 ? "On" : "Off";
    }
    return String(first);
  }
  return value === null ? "(empty)" : String(value);
}

function clip(text: string, length = 160): string {
  return text.length > length ? `${text.slice(0, length - 1)}…` : text;
}

/**
 * Settings › Overwritten (ADR 0021): every value an edit made elsewhere
 * replaced, with what it was, when and who wrote it. Bring back makes it a
 * new edit now (what it replaces is kept in turn); Dismiss puts one away
 * and Show dismissed brings it back to the list. Nothing is deleted.
 */
function Overwritten({ active }: { active: boolean }) {
  const { overwritten: changed } = useAccount();
  const [versions, setVersions] = useState<OverwrittenVersion[] | null>(null);
  const [count, setCount] = useState(0);
  const [showDismissed, setShowDismissed] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = () => Promise.all([accountApi.overwritten(showDismissed), accountApi.countOverwritten()])
    .then(([list, n]) => { setVersions(list); setCount(n); })
    .catch((reason) => setError(errorMessage(reason)));
  useEffect(() => {
    if (active) void load();
  }, [active, showDismissed, changed]);

  async function act(version: OverwrittenVersion, action: (id: string) => Promise<unknown>) {
    setBusy(version.id);
    setError(null);
    try {
      await action(version.id);
      await load();
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(null);
    }
  }

  return (
    <section className="settings-section" aria-labelledby="settings-overwritten">
      <h2 className="settings-heading" id="settings-overwritten">
        Overwritten{count > 0 && ` (${count})`}
      </h2>
      <p className="settings-hint">
        When the same thing was changed in two places that had not seen each other, the change made
        last is kept and the other is listed here, so you can bring it back.
      </p>
      {versions && versions.length === 0 && (
        <p className="settings-hint">Nothing has been overwritten.</p>
      )}
      {versions && versions.length > 0 && (
        <ul className="settings-backups" aria-label="Overwritten versions">
          {versions.map((version) => {
            const field = FIELD_LABELS[version.field] ?? version.field;
            const kind = KIND_LABELS[version.kind] ?? "";
            const where = version.itemTitle ? `${kind} “${clip(version.itemTitle, 60)}”` : kind;
            const label = `${field}${where ? ` of ${where}` : ""}`;
            return (
              <li key={version.id} className="settings-backup" aria-label={label}>
                <div>
                  <strong>{label}</strong>
                  <p className="settings-hint">{clip(shownValue(version))}</p>
                  <p className="settings-hint">
                    Written by {version.writerName} on {when.format(new Date(version.editedAt))};
                    replaced {when.format(new Date(version.overwrittenAt))}.
                  </p>
                </div>
                <div className="settings-shortcut-row">
                  {version.dismissedAt === null ? (
                    <>
                      <button type="button" className="button button-small" disabled={busy !== null}
                        onClick={() => void act(version, accountApi.bringBack)}>
                        Bring back
                      </button>
                      <button type="button" className="button button-small" disabled={busy !== null}
                        onClick={() => void act(version, accountApi.dismissOverwritten)}>
                        Dismiss
                      </button>
                    </>
                  ) : (
                    <button type="button" className="button button-small" disabled={busy !== null}
                      onClick={() => void act(version, accountApi.undismissOverwritten)}>
                      Undismiss
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
      <label className="settings-choice">
        <input type="checkbox" checked={showDismissed} onChange={(event) => setShowDismissed(event.target.checked)} />
        <span>Show dismissed</span>
      </label>
      {error && <p className="settings-hint settings-hint--error" role="alert">{error}</p>}
    </section>
  );
}

function AgentKeys({ active }: { active: boolean }) {
  const [keys, setKeys] = useState<AgentKey[] | null>(null);
  const [name, setName] = useState("");
  const [secret, setSecret] = useState<{ name: string; secret: string } | null>(null);
  const [revoking, setRevoking] = useState<AgentKey | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = () => accountApi.keys().then(setKeys).catch((reason) => setError(errorMessage(reason)));
  useEffect(() => {
    if (active) void load();
  }, [active]);

  async function create() {
    setError(null);
    try {
      const made = await accountApi.createKey(name.trim());
      setSecret({ name: made.key.name, secret: made.secret });
      setName("");
      await load();
    } catch (reason) {
      setError(errorMessage(reason));
    }
  }

  async function revoke(key: AgentKey) {
    setRevoking(null);
    setError(null);
    try {
      await accountApi.revokeKey(key.id);
      await load();
    } catch (reason) {
      setError(errorMessage(reason));
    }
  }

  return (
    <section className="settings-section" aria-labelledby="settings-agent-keys">
      <h2 className="settings-heading" id="settings-agent-keys">Agent Keys</h2>
      <p className="settings-hint">
        An Agent Key lets the tasknotes command or an AI client reach your Account. It never shows
        Notes marked Exclude from AI.
      </p>
      <form className="settings-shortcut-row" onSubmit={(event) => { event.preventDefault(); void create(); }}>
        <label className="settings-field">
          <span>Name</span>
          <input type="text" value={name} maxLength={60} placeholder="Claude on my laptop"
            onChange={(event) => setName(event.target.value)} />
        </label>
        <button type="submit" className="button button-small" disabled={!name.trim()}>Create key</button>
      </form>
      {secret && (
        <div className="settings-confirm" role="group" aria-label={`The key ${secret.name}`}>
          <p className="settings-hint">Copy it now: this is the only time Tasknotes shows it.</p>
          <code className="agent-key-secret">{secret.secret}</code>
          <div className="settings-shortcut-row">
            <button type="button" className="button button-small"
              onClick={() => void navigator.clipboard?.writeText(secret.secret)}>
              Copy
            </button>
            <button type="button" className="button button-small" onClick={() => setSecret(null)}>Done</button>
          </div>
        </div>
      )}
      {keys && keys.length > 0 && (
        <ul className="settings-backups" aria-label="Agent Keys">
          {keys.map((key) => (
            <li key={key.id} className="settings-backup">
              <span>{key.name}</span>
              <span className="settings-backup-kind">
                {key.last_used_at ? `Last used ${when.format(key.last_used_at)}` : "Never used"}
              </span>
              <button type="button" className="button button-small" aria-label={`Revoke ${key.name}`}
                onClick={() => setRevoking(key)}>
                Revoke…
              </button>
            </li>
          ))}
        </ul>
      )}
      {keys && keys.length === 0 && <p className="settings-hint">No Agent Keys yet.</p>}
      {revoking && (
        <div className="settings-confirm" role="group" aria-label={`Revoke ${revoking.name}?`}>
          <p className="settings-hint">Revoke {revoking.name}? Whatever uses it stops working at once.</p>
          <div className="settings-shortcut-row">
            <button type="button" className="button button-small button-primary" onClick={() => revoke(revoking)}>
              Revoke
            </button>
            <button type="button" className="button button-small" onClick={() => setRevoking(null)}>Cancel</button>
          </div>
        </div>
      )}
      {error && <p className="settings-hint settings-hint--error" role="alert">{error}</p>}
    </section>
  );
}

type Move =
  | { step: "idle" }
  | { step: "reading" }
  | { step: "read"; before: Counts; backup: string }
  | { step: "sending"; before: Counts }
  | { step: "done"; report: MoveReport };

function MoveData() {
  const { state } = useAccount();
  const [move, setMove] = useState<Move>({ step: "idle" });
  const [error, setError] = useState<string | null>(null);

  async function read() {
    setError(null);
    setMove({ step: "reading" });
    try {
      const preview = await accountApi.prepareMove();
      setMove({ step: "read", ...preview });
    } catch (reason) {
      setError(errorMessage(reason));
      setMove({ step: "idle" });
    }
  }

  async function send(before: Counts) {
    setError(null);
    setMove({ step: "sending", before });
    try {
      const report = await accountApi.sendMove();
      setMove({ step: "done", report });
      accountStore.setState(await accountApi.state());
    } catch (reason) {
      setError(errorMessage(reason));
      setMove({ step: "idle" });
    }
  }

  const report = move.step === "done" ? move.report : state?.moved?.report;
  return (
    <section className="settings-section" aria-labelledby="settings-move">
      <h2 className="settings-heading" id="settings-move">Data from before Accounts</h2>
      {report ? (
        <>
          <p className="settings-hint" role="status">
            {state?.moved ? `Moved into your Account on ${when.format(state.moved.movedAt)}. ` : ""}
            Every table arrived with the same number of rows. The copy taken before the move stays on this Mac:
            {" "}{report.backup}
          </p>
          <CountsTable before={report.before} after={report.after} />
        </>
      ) : (
        <>
          <p className="settings-hint">
            The Tasks and Notes from before you signed in are still on this Mac. Moving them copies everything,
            unchanged, into your Account, which must hold nothing yet. They stay on this Mac too.
          </p>
          {move.step === "idle" && (
            <div className="settings-shortcut-row">
              <button type="button" className="button button-small" onClick={read}>Read the data on this Mac…</button>
            </div>
          )}
          {move.step === "reading" && <p className="settings-hint" role="status">Reading and backing up…</p>}
          {(move.step === "read" || move.step === "sending") && (
            <>
              <CountsTable before={move.before} />
              {move.step === "read" && (
                <div className="settings-confirm" role="group" aria-label="Move this data into your Account?">
                  <p className="settings-hint">
                    Move this into your Account? A backup was kept first: {move.backup}
                  </p>
                  <div className="settings-shortcut-row">
                    <button type="button" className="button button-small button-primary" onClick={() => send(move.before)}>
                      Move into my Account
                    </button>
                    <button type="button" className="button button-small" onClick={() => setMove({ step: "idle" })}>
                      Cancel
                    </button>
                  </div>
                </div>
              )}
              {move.step === "sending" && <p className="settings-hint" role="status">Moving…</p>}
            </>
          )}
        </>
      )}
      {error && <p className="settings-hint settings-hint--error" role="alert">{error}</p>}
    </section>
  );
}

function CountsTable({ before, after }: { before: Counts; after?: Counts }) {
  return (
    <table className="move-counts" aria-label={after ? "Rows before and after the move" : "Rows on this Mac"}>
      <thead>
        <tr>
          <th scope="col">Table</th>
          <th scope="col">On this Mac</th>
          {after && <th scope="col">In your Account</th>}
        </tr>
      </thead>
      <tbody>
        {ordered(before).map((table) => (
          <tr key={table}>
            <th scope="row">{labelOf(table)}</th>
            <td>{before[table]}</td>
            {after && <td>{after[table] ?? 0}{after[table] === before[table] ? "" : " (differs)"}</td>}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
