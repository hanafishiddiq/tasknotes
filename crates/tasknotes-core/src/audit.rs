//! Audit Entries (ADR-0005): an append-only record that an official
//! interface made, or tried and was refused, a consequential change.
//!
//! An entry names the interface, the action, the entity id, the outcome, an
//! error code and a revision. It never holds a title, description, note or
//! any other user text, so reading the audit log cannot leak content.

use crate::db::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;
use uuid::Uuid;

use crate::tasks::{TaskError, TaskStore, current_millis};

/// The official interface a store acts for. The desktop is the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Interface {
    #[default]
    Desktop,
    /// The website (batch 6): the person's own window in a browser.
    Web,
    Cli,
    Mcp,
}

impl Interface {
    /// Whether this interface may replace all data with a Backup: the
    /// person in the window, or at a terminal (the CLI asks them first).
    /// No wildcard arm: a new interface must decide.
    pub fn may_restore(self) -> bool {
        match self {
            Self::Desktop | Self::Web | Self::Cli => true,
            Self::Mcp => false,
        }
    }

    /// Whether this is the person's own window, on the Mac or in a browser:
    /// it sees private Notes and decides Bulk Changes. No wildcard arm.
    pub fn is_persons_own(self) -> bool {
        match self {
            Self::Desktop | Self::Web => true,
            Self::Cli | Self::Mcp => false,
        }
    }

    /// The person's own interfaces as an SQL list, `('desktop', 'web')`:
    /// whose Audit Entries record a person's decisions.
    pub(crate) fn persons_own_sql() -> String {
        let own: Vec<String> = [Self::Desktop, Self::Web, Self::Cli, Self::Mcp]
            .into_iter()
            .filter(|i| i.is_persons_own())
            .map(|i| format!("'{}'", i.as_str()))
            .collect();
        format!("({})", own.join(", "))
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Web => "web",
            Self::Cli => "cli",
            Self::Mcp => "mcp",
        }
    }

    pub(crate) fn from_sql(value: &str) -> Option<Self> {
        match value {
            "desktop" => Some(Self::Desktop),
            "web" => Some(Self::Web),
            "cli" => Some(Self::Cli),
            "mcp" => Some(Self::Mcp),
            _ => None,
        }
    }
}

macro_rules! actions {
    ($($variant:ident => $text:literal),+ $(,)?) => {
        /// What was changed, named `<entity>.<verb>`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
        pub enum AuditAction { $(#[serde(rename = $text)] $variant),+ }

        impl AuditAction {
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            fn from_sql(value: &str) -> Option<Self> {
                match value { $($text => Some(Self::$variant),)+ _ => None }
            }

        }
    };
}

actions! {
    TaskCreate => "task.create",
    TaskUpdate => "task.update",
    TaskChange => "task.change",
    TaskProgress => "task.progress",
    TaskDetails => "task.details",
    TaskMove => "task.move",
    TaskReorder => "task.reorder",
    TaskRemove => "task.remove",
    TaskRestore => "task.restore",
    TaskShowIn => "task.show_in",
    TaskHideFrom => "task.hide_from",
    ListCreate => "list.create",
    ListRename => "list.rename",
    ListReorder => "list.reorder",
    ListMove => "list.move",
    ListStyle => "list.style",
    ListRemove => "list.remove",
    ListRestore => "list.restore",
    NoteCreate => "note.create",
    NoteUpdate => "note.update",
    NoteMove => "note.move",
    NotePin => "note.pin",
    NoteRemove => "note.remove",
    NoteRestore => "note.restore",
    NotePrivacy => "note.privacy",
    FolderCreate => "folder.create",
    FolderRename => "folder.rename",
    FolderMove => "folder.move",
    FolderReorder => "folder.reorder",
    FolderStyle => "folder.style",
    FolderRemove => "folder.remove",
    FolderRestore => "folder.restore",
    LinkCreate => "link.create",
    LinkRemove => "link.remove",
    LinkRestore => "link.restore",
    SubtaskCreate => "subtask.create",
    SubtaskUpdate => "subtask.update",
    SubtaskMove => "subtask.move",
    SubtaskRemove => "subtask.remove",
    SubtaskRestore => "subtask.restore",
    TaskImageAdd => "task.image.add",
    BulkRequest => "bulk.request",
    BulkApprove => "bulk.approve",
    BulkDecline => "bulk.decline",
    BackupRestore => "backup.restore",
    PomodoroRecord => "pomodoro.record",
}

impl AuditAction {
    /// The table holding the entity this action changes, or `None` when
    /// the entity is not a row (a restore names a Backup id). No wildcard
    /// arm: a new action does not compile until it names its table.
    fn entity_table(self) -> Option<&'static str> {
        use AuditAction::*;
        Some(match self {
            TaskCreate | TaskUpdate | TaskChange | TaskProgress | TaskDetails | TaskMove
            | TaskReorder | TaskRemove | TaskRestore | TaskShowIn | TaskHideFrom => "tasks",
            ListCreate | ListRename | ListReorder | ListMove | ListStyle | ListRemove
            | ListRestore => "lists",
            NoteCreate | NoteUpdate | NoteMove | NotePin | NoteRemove | NoteRestore
            | NotePrivacy => "notes",
            FolderCreate | FolderRename | FolderMove | FolderReorder | FolderStyle
            | FolderRemove | FolderRestore => "note_folders",
            LinkCreate | LinkRemove | LinkRestore => "task_note_links",
            SubtaskCreate | SubtaskUpdate | SubtaskMove | SubtaskRemove | SubtaskRestore => {
                "task_subtasks"
            }
            TaskImageAdd => "task_images",
            BulkRequest | BulkApprove | BulkDecline => "bulk_requests",
            PomodoroRecord => "pomodoro_sessions",
            BackupRestore => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    Applied,
    Rejected,
}

impl AuditOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Rejected => "rejected",
        }
    }

    fn from_sql(value: &str) -> Option<Self> {
        match value {
            "applied" => Some(Self::Applied),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditEntry {
    /// No append number is exposed: to an AI interface its gaps would count
    /// the entries it may not see. Pages are ordered by append order inside
    /// the core and resumed from an entry id.
    pub id: String,
    pub created_at: i64,
    pub interface: Interface,
    pub action: AuditAction,
    pub entity_id: String,
    pub outcome: AuditOutcome,
    /// The stable error code of a rejected change.
    pub error_code: Option<String>,
    /// The revision a change produced, or the stale one a rejected change named.
    pub revision: Option<i64>,
    /// For a change the person approved in the desktop (`interface` is
    /// then `desktop`): the AI interface that asked for it.
    pub requested_by: Option<Interface>,
    /// The Account that acted (batch 6); `None` on a file used without one.
    pub account_id: Option<String>,
    /// The Agent Key an AI change came through (batch 6, ADR 0018).
    pub agent_key: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditPage {
    pub items: Vec<AuditEntry>,
    pub next_cursor: Option<String>,
}

/// What the window asks every few seconds: whether another process changed
/// anything since it last looked. Every change the CLI or an MCP client makes
/// leaves an Audit Entry, and an entry names no user text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutsideChanges {
    /// Where the log ends now; the window hands it back as `seen`.
    pub latest: i64,
    /// An applied entry after `seen` came from another interface. Always false without `seen`.
    pub changed: bool,
    /// Tasks another interface created after `seen`, oldest first: the window
    /// marks them as new (batch 3, Ticket 02). Always empty without `seen`.
    pub created_tasks: Vec<String>,
}

/// Schema v10: the audit table. Triggers refuse UPDATE and DELETE, so no
/// writer of this SQLite file can rewrite history.
pub(crate) fn migrate_v10(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(
        "CREATE TABLE audit_entries (
            sequence INTEGER PRIMARY KEY AUTOINCREMENT,
            id TEXT NOT NULL UNIQUE,
            created_at INTEGER NOT NULL,
            interface TEXT NOT NULL CHECK(interface IN ('desktop', 'cli', 'mcp')),
            action TEXT NOT NULL CHECK(length(action) BETWEEN 1 AND 40),
            entity_id TEXT NOT NULL CHECK(length(entity_id) BETWEEN 1 AND 64),
            outcome TEXT NOT NULL CHECK(outcome IN ('applied', 'rejected')),
            error_code TEXT CHECK(error_code IS NULL OR length(error_code) <= 40),
            revision INTEGER
         );
         CREATE INDEX audit_entries_entity ON audit_entries(entity_id, sequence DESC);
         CREATE TRIGGER audit_entries_append_only_update BEFORE UPDATE ON audit_entries
         BEGIN SELECT RAISE(ABORT, 'audit entries are append-only'); END;
         CREATE TRIGGER audit_entries_append_only_delete BEFORE DELETE ON audit_entries
         BEGIN SELECT RAISE(ABORT, 'audit entries are append-only'); END;
         PRAGMA user_version = 10;",
    )?;
    Ok(())
}

/// One entry to append; the store adds the id, time and interface.
struct NewAuditEntry<'a> {
    action: AuditAction,
    entity_id: &'a str,
    outcome: AuditOutcome,
    error_code: Option<&'static str>,
    revision: Option<i64>,
}

/// Who an entry is recorded under.
#[derive(Clone, Copy)]
struct Recorder<'a> {
    interface: Interface,
    /// For an approved Bulk Change, the AI interface that asked for it.
    requested_by: Option<Interface>,
    /// The signed-in Account.
    account: Option<&'a str>,
    /// The Agent Key an AI change came through.
    agent_key: Option<&'a str>,
}

impl<'a> Recorder<'a> {
    fn of(store: &'a TaskStore) -> Self {
        Self {
            interface: store.interface(),
            requested_by: store.requested_by(),
            account: store.account(),
            agent_key: store.agent_key(),
        }
    }
}

fn insert(conn: &Connection, recorder: Recorder, entry: &NewAuditEntry) -> Result<(), TaskError> {
    conn.execute(
        &format!(
            "INSERT INTO audit_entries (id, created_at, interface, action, entity_id, outcome,
                                        error_code, revision, requested_by, hidden_from_ai,
                                        account_id, agent_key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, {}, ?10, ?11)",
            crate::privacy::hidden_at_record_sql("?4", "?5")
        ),
        params![
            Uuid::new_v4().to_string(),
            current_millis()?,
            recorder.interface.as_str(),
            entry.action.as_str(),
            entry.entity_id,
            entry.outcome.as_str(),
            entry.error_code,
            entry.revision,
            recorder.requested_by.map(Interface::as_str),
            recorder.account,
            recorder.agent_key,
        ],
    )?;
    Ok(())
}

/// Schema v33 (batch 6, ADR 0017): the website is an interface, and every
/// Audit Entry may name the Account that acted. SQLite cannot change a
/// CHECK in place, so `audit_entries` and `bulk_requests` are rebuilt with
/// `web` in their interface lists, keeping every row, its append number,
/// and the table's indexes and triggers (append-only, feed).
pub(crate) fn migrate_v33(migration: &Transaction) -> Result<(), TaskError> {
    rebuild_with(
        migration,
        "audit_entries",
        &[
            (
                "CHECK(interface IN ('desktop', 'cli', 'mcp'))",
                "CHECK(interface IN ('desktop', 'web', 'cli', 'mcp'))",
            ),
            (
                "CHECK(requested_by IS NULL OR requested_by IN ('cli', 'mcp'))",
                "CHECK(requested_by IS NULL OR requested_by IN ('web', 'cli', 'mcp'))",
            ),
        ],
    )?;
    rebuild_with(
        migration,
        "bulk_requests",
        &[(
            "CHECK(requested_by IN ('desktop', 'cli', 'mcp'))",
            "CHECK(requested_by IN ('desktop', 'web', 'cli', 'mcp'))",
        )],
    )?;
    // A file set back to an older version keeps the column it gained.
    let has_account: bool = migration.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('audit_entries')
                       WHERE name = 'account_id')",
        params![],
        |row| row.get(0),
    )?;
    if !has_account {
        migration.execute_batch(
            "ALTER TABLE audit_entries ADD COLUMN account_id TEXT
               CHECK(account_id IS NULL OR length(account_id) BETWEEN 1 AND 64);",
        )?;
    }
    crate::db::set_schema_version(migration, 33)?;
    Ok(())
}

/// Schema v34 (batch 6, Ticket 02, ADR 0018): an Audit Entry names the
/// Agent Key an AI change came through. Adding a column keeps every row.
pub(crate) fn migrate_v34(migration: &Transaction) -> Result<(), TaskError> {
    let has_key: bool = migration.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('audit_entries')
                       WHERE name = 'agent_key')",
        params![],
        |row| row.get(0),
    )?;
    if !has_key {
        migration.execute_batch(
            "ALTER TABLE audit_entries ADD COLUMN agent_key TEXT
               CHECK(agent_key IS NULL OR length(agent_key) BETWEEN 1 AND 240);",
        )?;
    }
    crate::db::set_schema_version(migration, 34)?;
    Ok(())
}

/// Rebuilds `table` with each `(from, to)` replaced once in its definition:
/// rows (and so append numbers) copied as they are, then its indexes and
/// triggers made again from their own SQL. A definition that already holds
/// `to` keeps it; one that holds neither `to` nor exactly one `from` is
/// refused, so a schema that drifted is not guessed at.
fn rebuild_with(
    migration: &Transaction,
    table: &str,
    replacements: &[(&str, &str)],
) -> Result<(), TaskError> {
    let mut definition: String = migration.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![table],
        |row| row.get(0),
    )?;
    let mut changed = false;
    for (from, to) in replacements {
        if definition.contains(to) {
            continue;
        }
        changed = true;
        if definition.matches(from).count() != 1 {
            return Err(TaskError::InvalidCommand(format!(
                "{table} is not the schema this upgrade expects"
            )));
        }
        definition = definition.replacen(from, to, 1);
    }
    if !changed {
        return Ok(());
    }
    let rebuilt = format!("{table}_rebuilt");
    // From the column list on: SQLite may have quoted the name.
    let Some(rest) = definition.find('(').map(|at| &definition[at..]) else {
        return Err(TaskError::InvalidCommand(format!(
            "{table} is not the schema this upgrade expects"
        )));
    };
    let mut statement = migration.prepare(
        "SELECT sql FROM sqlite_master
         WHERE tbl_name = ?1 AND type IN ('index', 'trigger') AND sql IS NOT NULL
         ORDER BY type, name",
    )?;
    let dependents = statement
        .query_map(params![table], |row| row.get::<_, String>(0))?
        .collect::<crate::db::Result<Vec<_>>>()?;
    migration.execute_batch(&format!(
        "CREATE TABLE {rebuilt}{rest};
         INSERT INTO {rebuilt} SELECT * FROM {table};
         DROP TABLE {table};
         ALTER TABLE {rebuilt} RENAME TO {table};"
    ))?;
    for sql in dependents {
        migration.execute_batch(&format!("{sql};"))?;
    }
    Ok(())
}

/// Record, in the data a restore brings back, that it was restored: which
/// Backup or Snapshot (its id is the entity) and through which interface.
/// No user text.
pub(crate) fn record_restore(
    conn: &Connection,
    store: &TaskStore,
    backup_id: &str,
) -> Result<(), TaskError> {
    insert(
        conn,
        Recorder {
            requested_by: None,
            ..Recorder::of(store)
        },
        &NewAuditEntry {
            action: AuditAction::BackupRestore,
            entity_id: backup_id,
            outcome: AuditOutcome::Applied,
            error_code: None,
            revision: None,
        },
    )
}

/// A refusal worth keeping in history: a stale revision, or a write to
/// something in Removed. Input mistakes are not consequential changes.
fn meaningful_rejection(error: &TaskError) -> bool {
    matches!(error.code(), "revision_conflict" | "removed")
}

/// Record a refusal only against a row that exists, so an entry never holds
/// an arbitrary string the caller passed as an id.
fn insert_rejection(
    conn: &Connection,
    recorder: Recorder,
    entry: &NewAuditEntry,
) -> Result<(), TaskError> {
    let Some(table) = entry.action.entity_table() else {
        return Ok(());
    };
    let exists: bool = conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"),
        params![entry.entity_id],
        |row| row.get(0),
    )?;
    if exists {
        insert(conn, recorder, entry)?;
    }
    Ok(())
}

/// A change request that names the entity it changes and the revision the
/// caller last read; `audited` records a refusal against them.
pub(crate) trait Revisioned {
    fn target(&self) -> (&str, Option<i64>);
}

macro_rules! revisioned {
    ($($input:ty),+ $(,)?) => {
        $(impl Revisioned for $input {
            fn target(&self) -> (&str, Option<i64>) {
                (&self.id, Some(self.expected_revision))
            }
        })+
    };
}

revisioned!(
    crate::tasks::UpdateTask,
    crate::tasks::ChangeTask,
    crate::tasks::RecordProgress,
    crate::organization::UpdateTaskDetails,
    crate::organization::MoveTask,
    crate::custom_order::ReorderTask,
    crate::organization::RenameList,
    crate::organization::ReorderList,
    crate::organization::MoveList,
    crate::organization::SetListRemoved,
    crate::removed::SetRemoved,
    crate::notes::UpdateNote,
    crate::note_folders::RenameNoteFolder,
    crate::note_folders::MoveNoteFolder,
    crate::note_folders::ReorderNoteFolder,
    crate::style::SetStyle,
    crate::subtasks::UpdateSubtask,
    crate::subtasks::MoveSubtask,
    crate::subtasks::SetSubtaskRemoved,
    crate::also_in::ShowTaskIn,
);

impl Revisioned for crate::notes::MoveNote {
    fn target(&self) -> (&str, Option<i64>) {
        (&self.id, self.expected_revision)
    }
}

impl TaskStore {
    fn recorder(&self) -> Recorder<'_> {
        Recorder::of(self)
    }

    /// Whether the CLI or an MCP client changed something after `seen`: an
    /// applied entry from another interface. A refused call changed nothing, so
    /// it does not count. Desktop only: an append number would tell an AI
    /// interface how much it may not see. It walks only the entries since
    /// `seen`, so its cost does not grow with the log. It also names the Tasks
    /// those entries created, which the window marks as new.
    pub fn outside_changes(&self, seen: Option<i64>) -> Result<OutsideChanges, TaskError> {
        self.require_persons_own()?;
        let conn = self.connect()?;
        let latest = conn.query_row(
            "SELECT coalesce(max(sequence), 0) FROM audit_entries",
            [],
            |row| row.get(0),
        )?;
        // Applied entries another interface wrote after `seen`, up to `latest`:
        // one written meanwhile is left for the next look, so nothing is named twice.
        const OUTSIDE: &str =
            "sequence > ?1 AND sequence <= ?2 AND interface <> ?3 AND outcome = ?4";
        let (desktop, applied) = (Interface::Desktop.as_str(), AuditOutcome::Applied.as_str());
        let changed = match seen {
            Some(seen) => conn.query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM audit_entries WHERE {OUTSIDE})"),
                params![seen, latest, desktop, applied],
                |row| row.get(0),
            )?,
            None => false,
        };
        let created_tasks = match seen {
            Some(seen) if changed => conn
                .prepare(&format!(
                    "SELECT entity_id FROM audit_entries WHERE {OUTSIDE} AND action = ?5 ORDER BY sequence"
                ))?
                .query_map(
                    params![seen, latest, desktop, applied, AuditAction::TaskCreate.as_str()],
                    |row| row.get(0),
                )?
                .collect::<Result<Vec<String>, _>>()?,
            _ => Vec::new(),
        };
        Ok(OutsideChanges {
            latest,
            changed,
            created_tasks,
        })
    }

    /// Record a refusal about an entity in `conn`, outside any change: a
    /// stale Bulk Change approval names only the request.
    pub(crate) fn audit_rejected(
        &self,
        conn: &Connection,
        action: AuditAction,
        entity_id: &str,
        error_code: &'static str,
    ) -> Result<(), TaskError> {
        insert_rejection(
            conn,
            self.recorder(),
            &NewAuditEntry {
                action,
                entity_id,
                outcome: AuditOutcome::Rejected,
                error_code: Some(error_code),
                revision: None,
            },
        )
    }

    /// Record an applied change inside the transaction that makes it, so the
    /// change and its Audit Entry commit or roll back together.
    pub(crate) fn audit_applied(
        &self,
        tx: &Transaction,
        action: AuditAction,
        entity_id: &str,
        revision: impl Into<Option<i64>>,
    ) -> Result<(), TaskError> {
        let revision = revision.into();
        insert(
            tx,
            self.recorder(),
            &NewAuditEntry {
                action,
                entity_id,
                outcome: AuditOutcome::Applied,
                error_code: None,
                revision,
            },
        )
    }

    /// Run a change; when it is refused for a meaningful reason, record the
    /// refusal in its own transaction (the failed one has rolled back). The
    /// insert waits out the busy timeout like any write; if it still fails,
    /// the caller gets the original refusal wrapped in `AuditUnrecorded` so
    /// the adapter can say the history is incomplete.
    pub(crate) fn audited<I: Revisioned, T>(
        &self,
        action: AuditAction,
        input: I,
        change: impl FnOnce(I) -> Result<T, TaskError>,
    ) -> Result<T, TaskError> {
        self.audited_as_decided(input, |input| {
            change(input).map_err(|error| (action, error))
        })
    }

    /// As `audited`, for a change that decides its action inside its own
    /// transaction, from the row as the write finds it (a placement is a
    /// move or a reorder): a refusal comes back with the action it refused.
    pub(crate) fn audited_as_decided<I: Revisioned, T>(
        &self,
        input: I,
        change: impl FnOnce(I) -> Result<T, (AuditAction, TaskError)>,
    ) -> Result<T, TaskError> {
        let (entity_id, revision) = {
            let (id, revision) = input.target();
            (id.to_owned(), revision)
        };
        change(input).map_err(|(action, error)| self.refused(action, &entity_id, revision, error))
    }

    /// Records a refused change, when the refusal means something, and
    /// returns the error to give the caller (see `audited`).
    fn refused(
        &self,
        action: AuditAction,
        entity_id: &str,
        revision: Option<i64>,
        error: TaskError,
    ) -> TaskError {
        if !meaningful_rejection(&error) {
            return error;
        }
        let entry = NewAuditEntry {
            action,
            entity_id,
            outcome: AuditOutcome::Rejected,
            error_code: Some(error.code()),
            revision,
        };
        // Through `write` like every write, so a refusal racing
        // a restore is either in the live data before the restore
        // fences writers (and carried into the restored data) or
        // refused, never written into data that is being replaced.
        let recorded = self.write(|tx| insert_rejection(tx, self.recorder(), &entry));
        match recorded {
            Ok(()) => error,
            Err(_) => TaskError::AuditUnrecorded(Box::new(error)),
        }
    }

    /// Audit Entries newest first, optionally for one entity, in keyset pages
    /// of 1–100 entries.
    pub fn list_audit_entries(
        &self,
        entity_id: Option<&str>,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<AuditPage, TaskError> {
        if !(1..=100).contains(&limit) {
            return Err(TaskError::InvalidPageSize);
        }
        let conn = self.connect()?;
        // A cursor is the id of the last entry on the previous page. Ids are
        // random, so a cursor says nothing about entries this interface
        // cannot see; the append number it resolves to stays in the core.
        let before: Option<i64> = match cursor {
            None => None,
            Some(raw) => {
                let id = raw
                    .strip_prefix("a2|")
                    .filter(|id| Uuid::parse_str(id).is_ok())
                    .ok_or(TaskError::InvalidAuditCursor)?;
                Some(
                    conn.query_row(
                        "SELECT sequence FROM audit_entries WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()?
                    .ok_or(TaskError::InvalidAuditCursor)?,
                )
            }
        };
        let private = self.ai_audit_filter_sql();
        let mut statement = conn.prepare(&format!(
            "SELECT id, created_at, interface, action, entity_id, outcome, error_code, revision,
                    requested_by, account_id, agent_key
             FROM audit_entries
             WHERE (?1 IS NULL OR entity_id = ?1) AND (?2 IS NULL OR sequence < ?2) {private}
             ORDER BY sequence DESC LIMIT ?3"
        ))?;
        let mut items = statement
            .query_map(params![entity_id, before, i64::from(limit) + 1], |row| {
                let interface: String = row.get(2)?;
                let action: String = row.get(3)?;
                let outcome: String = row.get(5)?;
                Ok(AuditEntry {
                    id: row.get(0)?,
                    created_at: row.get(1)?,
                    interface: Interface::from_sql(&interface)
                        .ok_or_else(|| crate::tasks::invalid_db_text(2, interface))?,
                    action: AuditAction::from_sql(&action)
                        .ok_or_else(|| crate::tasks::invalid_db_text(3, action))?,
                    entity_id: row.get(4)?,
                    outcome: AuditOutcome::from_sql(&outcome)
                        .ok_or_else(|| crate::tasks::invalid_db_text(5, outcome))?,
                    error_code: row.get(6)?,
                    revision: row.get(7)?,
                    requested_by: match row.get::<_, Option<String>>(8)? {
                        None => None,
                        Some(value) => Some(
                            Interface::from_sql(&value)
                                .ok_or_else(|| crate::tasks::invalid_db_text(8, value))?,
                        ),
                    },
                    account_id: row.get(9)?,
                    agent_key: row.get(10)?,
                })
            })?
            .collect::<crate::db::Result<Vec<_>>>()?;
        let next_cursor = if items.len() > limit as usize {
            items.pop();
            items.last().map(|e| format!("a2|{}", e.id))
        } else {
            None
        };
        Ok(AuditPage { items, next_cursor })
    }
}
