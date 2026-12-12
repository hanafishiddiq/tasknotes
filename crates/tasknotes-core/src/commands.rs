//! Command envelopes and the change feed (batch 6, ADR 0016).
//!
//! A client sends a change as an [`Envelope`]: a core command by name, its
//! arguments, the feed sequence its data was read at, and its own id for the
//! change. [`TaskStore::run_command`] runs it in one transaction:
//! - the core's own writes run inside it, as savepoints;
//! - the rows they changed are captured by triggers and appended to the
//!   change feed under the next sequence number, with no gaps;
//! - the answer is kept under the client's id, so the same change sent again
//!   is answered from the first result and never applied twice.
//!
//! Readers follow the feed with [`TaskStore::feed_after`]. One that fell
//! more than 30 days behind, or read before a Restore, is told to resync.
//! The arguments are the same JSON the window sends today (camelCase).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bulk::BulkAction;
use crate::custom_order::ViewSort;
use crate::db::{OptionalExtension, Transaction, params};
use crate::overwritten::{DeviceEdit, FieldEdit, Notice};
use crate::tasks::{TaskError, TaskStore, current_millis};

/// How long the feed, and the answers kept for repeated changes, are kept.
pub const FEED_KEPT_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// The most feed entries one read returns.
pub const FEED_PAGE_MAX: u32 = 500;
const CLIENT_CHANGE_ID_MAX: usize = 100;

/// One change, as a client sends it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    /// A name from [`COMMANDS`].
    pub command: String,
    /// The command's arguments, as the window sends them.
    #[serde(default)]
    pub args: Value,
    /// The last feed sequence the client's data includes: 0 for none. A
    /// command read before a Restore is refused with `database_restored`.
    pub read_revision: i64,
    /// The client's id for this change, 1–100 characters.
    pub client_change_id: String,
    /// A device's change (ADR 0021): when it was made, by the device's clock
    /// corrected by its measured difference from the Account's. With it the
    /// change is decided field by field by the clock; without it (the CLI,
    /// MCP) the revision check stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<i64>,
    /// The fields the change changed against what the device read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldEdit>,
    /// The device's name, shown with its Overwritten Versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// Made before a Restore: kept as Overwritten Versions, not applied.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_as_overwritten: bool,
}

/// Why the core refused a command: its stable code and its message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub code: String,
    pub message: String,
}

/// What became of one command.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub client_change_id: String,
    pub ok: bool,
    /// The command's answer, as the window gets it today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Refusal>,
    /// The feed entry holding what it changed; none when it changed nothing.
    pub seq: Option<i64>,
    /// True when this is the answer kept from the first time it was sent.
    #[serde(default)]
    pub replayed: bool,
    /// What the person is told once about a device's change (ADR 0021).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<Notice>,
    /// The Account's clock when it answered, for a device to measure its
    /// own clock's difference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<i64>,
}

/// One row a change left: its table, its primary key and its new values,
/// or `None` when it is gone. Images' bytes are not in it (ADR 0020).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedRow {
    pub table: String,
    pub key: Value,
    pub row: Option<Value>,
}

/// One applied command in the feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedEntry {
    pub seq: i64,
    pub at: i64,
    pub command: String,
    pub client_change_id: Option<String>,
    pub interface: String,
    pub rows: Vec<FeedRow>,
}

/// The feed after a reader's position, or word that it must rebuild its
/// copy because what it is missing is no longer kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FeedRead {
    Entries {
        entries: Vec<FeedEntry>,
        last_seq: i64,
    },
    Resync {
        last_seq: i64,
        /// Because of a Restore, rather than a reader too far behind: its
        /// Pending Changes are kept as Overwritten Versions, not applied.
        #[serde(default)]
        restored: bool,
    },
}

/// One page of one table's rows, for a copy built from scratch. Read the
/// tables in [`fed_tables`] order, each page by page with `next_after`,
/// then follow the feed from the `last_seq` of the first page: replaying it
/// brings every row read meanwhile up to date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowsPage {
    pub table: String,
    pub rows: Vec<FeedRow>,
    /// The key to read the next page after; none on the last page.
    pub next_after: Option<Value>,
    /// The feed sequence this page was read at.
    pub last_seq: i64,
}

/// Every table a copy is built from, parents first.
pub fn fed_tables() -> Vec<&'static str> {
    FED_TABLES.iter().map(|(table, _)| *table).collect()
}

/// Which tables the feed covers, and whether their triggers are all there.
#[derive(Debug, Clone, Default)]
pub struct FeedCoverage {
    pub fed: Vec<String>,
    pub unclassified: Vec<String>,
    pub missing_triggers: Vec<String>,
}

/// Every table a copy needs, parents before the rows that point to them,
/// with its primary key.
pub(crate) const FED_TABLES: &[(&str, &[&str])] = &[
    ("account_settings", &["id"]),
    ("lists", &["id"]),
    ("note_folders", &["id"]),
    ("tags", &["name"]),
    ("tasks", &["id"]),
    ("notes", &["id"]),
    ("task_list_links", &["task_id", "list_id"]),
    ("task_tags", &["task_id", "tag_name"]),
    ("task_note_links", &["id"]),
    ("task_subtasks", &["id"]),
    ("task_images", &["id"]),
    ("progress_entries", &["sequence"]),
    ("pomodoro_sessions", &["sequence"]),
    ("bulk_requests", &["id"]),
    ("audit_entries", &["sequence"]),
    ("retired_revisions", &["entity_id"]),
    ("view_sorts", &["view"]),
    ("field_clocks", &["tbl", "item", "field"]),
    ("overwritten_versions", &["id"]),
];

/// Tables a copy keeps for itself: the feed's own, the version, the Restore
/// Epoch and SQLite's counters. Search tables (`*_fts*`) are rebuilt by
/// each copy's own triggers.
const UNFED_TABLES: &[&str] = &[
    "change_feed",
    "command_results",
    "feed_capture",
    "feed_state",
    "database_epoch",
    "schema_meta",
    "sqlite_sequence",
];

/// Schema v30 (batch 6, ADR 0016): the change feed. Triggers note each
/// changed row while a command runs (`feed_state.capturing`); the command
/// moves them into one feed entry. Writes made outside a command, as the
/// desktop makes today, note nothing. No row of the user's data changes.
pub(crate) fn migrate_v30(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(
        "CREATE TABLE feed_state (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             capturing INTEGER NOT NULL DEFAULT 0 CHECK (capturing IN (0, 1)),
             last_seq INTEGER NOT NULL DEFAULT 0 CHECK (last_seq >= 0),
             pruned_through INTEGER NOT NULL DEFAULT 0 CHECK (pruned_through >= 0),
             restored_at INTEGER NOT NULL DEFAULT 0 CHECK (restored_at >= 0)
         );
         INSERT INTO feed_state (id) VALUES (1);
         CREATE TABLE change_feed (
             seq INTEGER PRIMARY KEY,
             at INTEGER NOT NULL,
             command TEXT NOT NULL CHECK (length(command) BETWEEN 1 AND 60),
             client_change_id TEXT CHECK (client_change_id IS NULL
                 OR length(client_change_id) BETWEEN 1 AND 100),
             interface TEXT NOT NULL CHECK (length(interface) BETWEEN 1 AND 20),
             rows TEXT NOT NULL
         );
         CREATE TABLE feed_capture (
             tbl TEXT NOT NULL,
             key TEXT NOT NULL,
             PRIMARY KEY (tbl, key)
         ) WITHOUT ROWID;
         CREATE TABLE command_results (
             client_change_id TEXT PRIMARY KEY
                 CHECK (length(client_change_id) BETWEEN 1 AND 100),
             at INTEGER NOT NULL,
             outcome TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE INDEX command_results_at ON command_results(at);",
    )?;
    // The tables v30 had; a later one adds its own (`add_capture_triggers`).
    for (table, key) in FED_TABLES {
        if migration.has_table(table)? {
            migration.execute_batch(&capture_triggers(table, key))?;
        }
    }
    crate::db::set_schema_version(migration, 30)?;
    Ok(())
}

/// Feeds a table added after v30, from its migration.
pub(crate) fn add_capture_triggers(migration: &Transaction, table: &str) -> Result<(), TaskError> {
    let (_, key) = FED_TABLES
        .iter()
        .find(|(name, _)| *name == table)
        .ok_or_else(|| TaskError::InvalidCommand(format!("{table} is not fed")))?;
    migration.execute_batch(&capture_triggers(table, key))?;
    Ok(())
}

/// The three triggers that note a row of `table` as changed. An update
/// notes the old key too, so a renamed key reaches copies as gone.
fn capture_triggers(table: &str, key: &[&str]) -> String {
    let of = |row: &str| {
        let parts: Vec<String> = key.iter().map(|c| format!("{row}.{c}")).collect();
        format!("('{table}', json_array({}))", parts.join(", "))
    };
    let trigger = |event: &str, values: String| {
        format!(
            "CREATE TRIGGER feed_{table}_{event} AFTER {} ON {table}
             WHEN (SELECT capturing FROM feed_state WHERE id = 1)
             BEGIN INSERT OR IGNORE INTO feed_capture (tbl, key) VALUES {values}; END;\n",
            event.to_uppercase()
        )
    };
    [
        trigger("insert", of("NEW")),
        trigger("update", format!("{}, {}", of("OLD"), of("NEW"))),
        trigger("delete", of("OLD")),
    ]
    .concat()
}

pub(crate) type Call = Box<dyn FnOnce(&TaskStore) -> Result<Value, TaskError>>;

/// What one command does inside its transaction.
type Work = Box<dyn FnOnce(&TaskStore, &Transaction, &mut Vec<Notice>) -> Result<Value, TaskError>>;

/// The time and writer a command's field clocks are stamped with.
struct Edit {
    at: i64,
    writer: String,
    writer_name: String,
    /// A change read before a Restore, kept rather than applied.
    keep: bool,
}

fn args<T: DeserializeOwned>(name: &str, args: Value) -> Result<T, TaskError> {
    serde_json::from_value(args)
        .map_err(|e| TaskError::InvalidCommand(format!("Invalid arguments for {name}: {e}")))
}

fn answer<T: Serialize>(value: Result<T, TaskError>) -> Result<Value, TaskError> {
    serde_json::to_value(value?).map_err(|e| TaskError::InvalidCommand(e.to_string()))
}

macro_rules! commands {
    ($($name:literal => |$store:ident, $a:ident: $ty:ty| $body:expr,)*) => {
        /// Every command an envelope can name: the core's writes, as the
        /// window names them. File Backups, restore and export are not
        /// commands; Snapshots replace them online (ADR 0020).
        pub const COMMANDS: &[&str] = &[$($name),*];

        pub(crate) fn parse(name: &str, value: Value) -> Result<Call, TaskError> {
            match name {
                $($name => {
                    let $a: $ty = args(name, value)?;
                    Ok(Box::new(move |$store: &TaskStore| answer($body)))
                })*
                other => Err(TaskError::InvalidCommand(format!("Unknown command {other:?}"))),
            }
        }
    };
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateTaskIn {
    title: String,
    description: String,
    #[serde(default)]
    list_id: Option<String>,
}

#[derive(Deserialize)]
struct ById {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ByRevision {
    id: String,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkIn {
    task_id: String,
    note_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ByLink {
    link_id: String,
}

#[derive(Deserialize)]
struct BulkIn {
    action: BulkAction,
    ids: Vec<String>,
}

commands! {
    "create_task" => |s, a: CreateTaskIn| s.create_task_in_list(
        crate::tasks::CreateTask { title: a.title, description: a.description },
        a.list_id.as_deref(),
    ),
    "update_task" => |s, a: crate::tasks::UpdateTask| s.update_task(a),
    "patch_task" => |s, a: crate::tasks::PatchTask| s.patch_task(a),
    "change_task" => |s, a: crate::tasks::ChangeTask| s.change_task(a),
    "record_progress" => |s, a: crate::tasks::RecordProgress| s.record_progress(a),
    "update_task_details" => |s, a: crate::organization::UpdateTaskDetails| s.update_task_details(a),
    "patch_task_details" => |s, a: crate::organization::PatchTaskDetails| s.patch_task_details(a),
    "move_task" => |s, a: crate::organization::MoveTask| s.move_task(a),
    "reorder_task" => |s, a: crate::custom_order::ReorderTask| s.reorder_task(a),
    "show_task_in" => |s, a: crate::also_in::ShowTaskIn| s.show_task_in(a),
    "hide_task_from" => |s, a: crate::also_in::ShowTaskIn| s.hide_task_from(a),
    "set_task_removed" => |s, a: crate::removed::SetRemoved| s.set_task_removed(a),
    "set_view_sort" => |s, a: ViewSort| s.set_view_sort(&a.view, a.sort),
    "set_time_zone" => |s, a: crate::account_settings::SetTimeZone| s.set_time_zone(a),
    "create_list" => |s, a: crate::organization::CreateList| s.create_list(a),
    "create_sub_list" => |s, a: crate::organization::CreateSubList| s.create_sub_list(a),
    "rename_list" => |s, a: crate::organization::RenameList| s.rename_list(a),
    "reorder_list" => |s, a: crate::organization::ReorderList| s.reorder_list(a),
    "place_list" => |s, a: crate::organization::PlaceList| s.place_list(a),
    "move_list" => |s, a: crate::organization::MoveList| s.move_list(a),
    "set_list_removed" => |s, a: crate::organization::SetListRemoved| s.set_list_removed(a),
    "set_list_style" => |s, a: crate::style::SetStyle| s.set_list_style(a),
    "create_note" => |s, a: crate::notes::CreateNote| s.create_note(a),
    "update_note" => |s, a: crate::notes::UpdateNote| s.update_note(a),
    "move_note" => |s, a: crate::notes::MoveNote| s.move_note(a),
    "set_note_pinned" => |s, a: crate::notes::SetNotePinned| s.set_note_pinned(a),
    "set_note_exclude_from_ai" => |s, a: crate::privacy::SetNoteExcludeFromAi| s.set_note_exclude_from_ai(a),
    "set_note_removed" => |s, a: crate::removed::SetRemoved| s.set_note_removed(a),
    "create_note_folder" => |s, a: crate::note_folders::CreateNoteFolder| s.create_note_folder(a),
    "rename_note_folder" => |s, a: crate::note_folders::RenameNoteFolder| s.rename_note_folder(a),
    "move_note_folder" => |s, a: crate::note_folders::MoveNoteFolder| s.move_note_folder(a),
    "place_note_folder" => |s, a: crate::note_folders::PlaceNoteFolder| s.place_note_folder(a),
    "reorder_note_folder" => |s, a: crate::note_folders::ReorderNoteFolder| s.reorder_note_folder(a),
    "set_note_folder_removed" => |s, a: crate::removed::SetRemoved| s.set_note_folder_removed(a),
    "set_note_folder_style" => |s, a: crate::style::SetStyle| s.set_note_folder_style(a),
    "link_note" => |s, a: LinkIn| s.link_note(&a.task_id, &a.note_id),
    "unlink_note" => |s, a: ByLink| s.unlink_note(&a.link_id),
    "restore_link" => |s, a: ByLink| s.restore_link(&a.link_id),
    "add_subtask" => |s, a: crate::subtasks::AddSubtask| s.add_subtask(a),
    "update_subtask" => |s, a: crate::subtasks::UpdateSubtask| s.update_subtask(a),
    "move_subtask" => |s, a: crate::subtasks::MoveSubtask| s.move_subtask(a),
    "remove_subtask" => |s, a: ByRevision| s.remove_subtask(&a.id, a.expected_revision),
    "restore_subtask" => |s, a: ByRevision| s.restore_subtask(&a.id, a.expected_revision),
    "request_bulk" => |s, a: BulkIn| s.request_bulk(a.action, a.ids),
    "approve_bulk_request" => |s, a: ById| s.approve_bulk_request(&a.id),
    "decline_bulk_request" => |s, a: ById| s.decline_bulk_request(&a.id),
    "record_pomodoro_session" => |s, a: crate::pomodoro::EndedSession| s.record_pomodoro_session(a),
    "bring_back_overwritten" => |s, a: crate::overwritten::OverwrittenId| s.bring_back_overwritten(&a.id),
    "dismiss_overwritten" => |s, a: crate::overwritten::OverwrittenId| s.dismiss_overwritten(&a.id, true),
    "undismiss_overwritten" => |s, a: crate::overwritten::OverwrittenId| s.dismiss_overwritten(&a.id, false),
}

struct FeedState {
    last_seq: i64,
    pruned_through: i64,
    restored_at: i64,
}

fn feed_state(conn: &crate::db::Connection) -> Result<FeedState, TaskError> {
    Ok(conn.query_row(
        "SELECT last_seq, pruned_through, restored_at FROM feed_state WHERE id = 1",
        [],
        |row| {
            Ok(FeedState {
                last_seq: row.get(0)?,
                pruned_through: row.get(1)?,
                restored_at: row.get(2)?,
            })
        },
    )?)
}

impl TaskStore {
    /// Runs one envelope: see the module. `Err` means it did not run at all
    /// and nothing changed (an unknown command, arguments it cannot read, a
    /// position it never gave, data read before a Restore). A refusal by the
    /// core is an `Ok` outcome that is not `ok`, kept and fed like any other,
    /// with the rejected Audit Entry the core wrote for it.
    pub fn run_command(&self, envelope: Envelope) -> Result<Outcome, TaskError> {
        self.run_command_at(envelope, current_millis()?)
    }

    /// [`Self::run_command`] at the Account's time `now`.
    pub fn run_command_at(&self, envelope: Envelope, now: i64) -> Result<Outcome, TaskError> {
        // Unknown or unreadable: refused before anything runs.
        drop(parse(&envelope.command, envelope.args.clone())?);
        // Who writes, once. Only the person's own interface sends a device's
        // edit time; anything an AI interface claims of one is ignored, so
        // it keeps its revision check and its `database_restored`.
        let (writer, writer_name) = crate::overwritten::writer_of(
            self,
            Some(&envelope.client_change_id),
            envelope.device_name.as_deref(),
        );
        let device = envelope
            .edited_at
            .filter(|_| self.interface().is_persons_own())
            .map(|edited_at| DeviceEdit {
                edited_at,
                read_revision: envelope.read_revision,
                fields: envelope.fields.clone(),
                keep: envelope.keep_as_overwritten,
                writer: writer.clone(),
                writer_name: writer_name.clone(),
            });
        let edit = Edit {
            at: device.as_ref().map_or(now, |d| d.edited_at),
            keep: device.as_ref().is_some_and(|d| d.keep),
            writer,
            writer_name,
        };
        let command = envelope.command.clone();
        let args = envelope.args;
        let work: Work = Box::new(
            move |store: &TaskStore, tx: &Transaction, notices: &mut Vec<Notice>| match &device {
                Some(edit) => {
                    crate::overwritten::run_device(store, tx, &command, args, edit, now, notices)
                }
                None => parse(&command, args)?(store),
            },
        );
        self.run_call(
            &envelope.command,
            envelope.read_revision,
            envelope.client_change_id,
            now,
            edit,
            work,
        )
    }

    /// Records an image whose bytes the Worker has just stored in R2
    /// (ADR 0020), as the command `add_stored_task_image`: fed, audited and
    /// answered once per `client_change_id` like any other. Not in
    /// [`COMMANDS`]: only the Worker, which holds the bytes, may say so.
    pub fn run_stored_image(
        &self,
        image: crate::task_images::StoredImage,
        read_revision: i64,
        client_change_id: String,
    ) -> Result<Outcome, TaskError> {
        let work: Work = Box::new(move |s: &TaskStore, _: &Transaction, _: &mut Vec<Notice>| {
            // ADR 0012: images are the person's; AI only keeps references.
            s.require_persons_own()?;
            let now = current_millis()?;
            answer(s.write(|tx| crate::task_images::record_stored(s, tx, &image, now)))
        });
        let now = current_millis()?;
        let (writer, writer_name) =
            crate::overwritten::writer_of(self, Some(&client_change_id), None);
        self.run_call(
            "add_stored_task_image",
            read_revision,
            client_change_id,
            now,
            Edit {
                at: now,
                writer,
                writer_name,
                keep: false,
            },
            work,
        )
    }

    fn run_call(
        &self,
        command: &str,
        read_revision: i64,
        id: String,
        now: i64,
        edit: Edit,
        work: Work,
    ) -> Result<Outcome, TaskError> {
        if id.is_empty() || id.chars().count() > CLIENT_CHANGE_ID_MAX {
            return Err(TaskError::InvalidCommand(
                "client_change_id must be 1–100 characters".into(),
            ));
        }
        self.in_one_command(|| {
            self.write(|tx| {
                let state = feed_state(tx)?;
                if read_revision < 0 || read_revision > state.last_seq {
                    return Err(TaskError::InvalidCommand(format!(
                        "read_revision must be between 0 and {}",
                        state.last_seq
                    )));
                }
                // A device's change read before a Restore is kept as
                // Overwritten Versions instead (ADR 0021). An image only
                // adds and cannot conflict, so it is added: refused, the
                // Mac would rebuild and send it again for ever.
                if read_revision < state.restored_at
                    && !edit.keep
                    && command != "add_stored_task_image"
                {
                    return Err(TaskError::DatabaseRestored);
                }
                prune(tx, now)?;
                if let Some(mut kept) = kept_outcome(tx, &id)? {
                    kept.now = Some(now);
                    return Ok(kept);
                }
                tx.execute("UPDATE feed_state SET capturing = 1 WHERE id = 1", ())?;
                crate::overwritten::set_edit(tx, edit.at, &edit.writer, &edit.writer_name)?;
                let mut notices = Vec::new();
                let answer = crate::ids::seeded(&id, || work(self, tx, &mut notices));
                tx.execute("UPDATE feed_state SET capturing = 0 WHERE id = 1", ())?;
                if let Err(error) = &answer
                    && matches!(error.code(), "storage_unavailable" | "database_restored")
                {
                    // Not an answer to keep: the same change may run later.
                    return Err(answer.unwrap_err());
                }
                let rows = drain_capture(tx)?;
                let seq = if rows.is_empty() {
                    None
                } else {
                    Some(append(tx, now, command, Some(&id), self, &rows)?)
                };
                let outcome = match answer {
                    Ok(result) => Outcome {
                        client_change_id: id.clone(),
                        ok: true,
                        result: Some(result),
                        seq,
                        notices,
                        ..Outcome::default()
                    },
                    Err(error) => Outcome {
                        client_change_id: id.clone(),
                        ok: false,
                        error: Some(Refusal {
                            code: error.code().into(),
                            message: error.to_string(),
                        }),
                        seq,
                        ..Outcome::default()
                    },
                };
                let kept = serde_json::to_string(&outcome)
                    .map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
                tx.execute(
                    "INSERT INTO command_results (client_change_id, at, outcome) VALUES (?1, ?2, ?3)",
                    params![id, now, kept],
                )?;
                Ok(Outcome {
                    now: Some(now),
                    ..outcome
                })
            })
        })
    }

    /// One AI call outside a command envelope, such as a remote MCP tool
    /// (batch 6, Ticket 02): its writes nest in one transaction, and the rows
    /// they touched reach the change feed as one entry named `name`, so every
    /// copy sees what an agent changed. A call that writes nothing appends
    /// nothing. Returns the call's own answer and the entry's sequence.
    pub fn run_fed<T>(
        &self,
        name: &str,
        call: impl FnOnce(&TaskStore) -> T,
    ) -> Result<(T, Option<i64>), TaskError> {
        if !is_fed_name(name) {
            return Err(TaskError::InvalidCommand(
                "a fed call's name is 1–60 characters".into(),
            ));
        }
        let now = current_millis()?;
        self.in_one_command(|| {
            self.write(|tx| {
                prune(tx, now)?;
                tx.execute("UPDATE feed_state SET capturing = 1 WHERE id = 1", ())?;
                let (writer, writer_name) = crate::overwritten::writer_of(self, None, None);
                crate::overwritten::set_edit(tx, now, &writer, &writer_name)?;
                let answer = call(self);
                tx.execute("UPDATE feed_state SET capturing = 0 WHERE id = 1", ())?;
                let rows = drain_capture(tx)?;
                let seq = if rows.is_empty() {
                    None
                } else {
                    Some(append(tx, now, name, None, self, &rows)?)
                };
                Ok((answer, seq))
            })
        })
    }

    /// One command's writes on one connection, so they nest in its
    /// transaction. A Durable Object has only the one storage already.
    pub(crate) fn in_one_command<T>(
        &self,
        f: impl FnOnce() -> Result<T, TaskError>,
    ) -> Result<T, TaskError> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.db().pinned().is_none() {
            let conn = crate::tasks::open_connection(self.db().path())?;
            conn.enable_foreign_keys()?;
            return self.db().pin(conn, f);
        }
        f()
    }

    /// The feed after `after`, at most `limit` entries (1–500).
    pub fn feed_after(&self, after: i64, limit: u32) -> Result<FeedRead, TaskError> {
        // Every row, private Notes included: the person's own windows only.
        self.require_persons_own()?;
        if limit == 0 || limit > FEED_PAGE_MAX {
            return Err(TaskError::InvalidPageSize);
        }
        let conn = self.connect()?;
        let tx = conn.transaction()?;
        let state = feed_state(&tx)?;
        if after < 0 || after > state.last_seq {
            return Err(TaskError::InvalidFeedPosition);
        }
        if after < state.pruned_through.max(state.restored_at) {
            return Ok(FeedRead::Resync {
                last_seq: state.last_seq,
                restored: after < state.restored_at,
            });
        }
        let mut stmt = tx.prepare(
            "SELECT seq, at, command, client_change_id, interface, rows
             FROM change_feed WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )?;
        let raw = stmt
            .query_map(params![after, i64::from(limit)], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut entries = Vec::with_capacity(raw.len());
        for (seq, at, command, client_change_id, interface, rows) in raw {
            entries.push(FeedEntry {
                seq,
                at,
                command,
                client_change_id,
                interface,
                rows: serde_json::from_str(&rows).map_err(|_| TaskError::InvalidFeedPosition)?,
            });
        }
        Ok(FeedRead::Entries {
            entries,
            last_seq: state.last_seq,
        })
    }

    /// One page of `table` (a name from [`fed_tables`]), in key order after
    /// `after` (a key as the feed gives it), at most `limit` rows (1–500).
    pub fn rows_page(
        &self,
        table: &str,
        after: Option<&Value>,
        limit: u32,
    ) -> Result<RowsPage, TaskError> {
        self.require_persons_own()?;
        let Some((table, key)) = FED_TABLES.iter().find(|(name, _)| *name == table) else {
            return Err(TaskError::InvalidCommand(format!(
                "Unknown table {table:?}"
            )));
        };
        if limit == 0 || limit > FEED_PAGE_MAX {
            return Err(TaskError::InvalidPageSize);
        }
        let after = match after {
            None => None,
            Some(Value::Array(parts)) if parts.len() == key.len() => {
                Some(serde_json::to_string(parts).map_err(|_| TaskError::InvalidCursor)?)
            }
            Some(_) => return Err(TaskError::InvalidCursor),
        };
        let columns = key
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let bound = (0..key.len())
            .map(|i| format!("json_extract(?1, '$[{i}]')"))
            .collect::<Vec<_>>()
            .join(", ");
        let conn = self.connect()?;
        let tx = conn.transaction()?;
        let last_seq = feed_state(&tx)?.last_seq;
        let values = row_values(&tx, table)?;
        // Two forms, so SQLite walks the key's index from `after` either way.
        let from = if after.is_some() {
            format!("WHERE ({columns}) > ({bound})")
        } else {
            "WHERE ?1 IS NULL".to_owned()
        };
        let sql = format!(
            "SELECT json_array({columns}), {values} FROM \"{table}\" {from}
             ORDER BY {columns} LIMIT ?2"
        );
        let mut stmt = tx.prepare(&sql)?;
        let raw = stmt
            .query_map(params![after, i64::from(limit) + 1], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let more = raw.len() > limit as usize;
        let mut rows = Vec::with_capacity(raw.len().min(limit as usize));
        for (key, row) in raw.into_iter().take(limit as usize) {
            rows.push(FeedRow {
                table: (*table).into(),
                key: serde_json::from_str(&key).map_err(|_| TaskError::InvalidCursor)?,
                row: Some(serde_json::from_str(&row).map_err(|_| TaskError::InvalidCursor)?),
            });
        }
        let next_after = if more {
            rows.last().map(|row| row.key.clone())
        } else {
            None
        };
        Ok(RowsPage {
            table: (*table).into(),
            rows,
            next_after,
            last_seq,
        })
    }

    /// The newest feed sequence: what a copy that has everything has read.
    pub fn feed_last_seq(&self) -> Result<i64, TaskError> {
        Ok(feed_state(&*self.connect()?)?.last_seq)
    }

    /// Forgets feed entries and kept answers older than 30 days before
    /// `now`. Every command does this as it runs.
    pub fn prune_feed_at(&self, now: i64) -> Result<(), TaskError> {
        self.write(|tx| prune(tx, now))
    }

    /// After a Restore (ADR 0020): one feed entry marks it, and every reader
    /// before it must resync, as every command read before it is refused.
    /// The restore that calls this must keep `last_seq` from before it, so
    /// sequence numbers never go back. Returns the marker's sequence.
    pub fn mark_feed_restored(&self) -> Result<i64, TaskError> {
        let now = current_millis()?;
        self.write(|tx| mark_restored_in(tx, self, now))
    }

    /// Checks that every table is fed or named as kept apart, and that each
    /// fed table has its three triggers: a migration that rebuilds a table
    /// drops them. For the tests and the Durable Object harness.
    pub fn feed_coverage(&self) -> Result<FeedCoverage, TaskError> {
        let conn = self.connect()?;
        let mut stmt =
            conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
        let tables = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'trigger'")?;
        let triggers = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut report = FeedCoverage::default();
        for table in tables {
            if FED_TABLES.iter().any(|(name, _)| *name == table) {
                for event in ["insert", "update", "delete"] {
                    let name = format!("feed_{table}_{event}");
                    if !triggers.contains(&name) {
                        report.missing_triggers.push(name);
                    }
                }
                report.fed.push(table);
            } else if !UNFED_TABLES.contains(&table.as_str())
                && !table.contains("_fts")
                && !is_host_table(&table)
            {
                report.unclassified.push(table);
            }
        }
        for name in crate::overwritten::clock_trigger_names() {
            if !triggers.contains(&name) {
                report.missing_triggers.push(name);
            }
        }
        Ok(report)
    }
}

/// A table the host keeps in the same database, not the core's: Cloudflare
/// reserves `_cf_` names, Miniflare adds `__miniflare_do_name`, and a
/// Device Copy keeps its Pending Changes in `copy_` tables.
fn is_host_table(name: &str) -> bool {
    name.starts_with("_cf_")
        || name.starts_with("__miniflare")
        // A Device Copy's own (`device_copy`), never in an Account.
        || name.starts_with("copy_")
}

fn prune(tx: &Transaction, now: i64) -> Result<(), TaskError> {
    let cutoff = now.saturating_sub(FEED_KEPT_MS);
    let oldest: Option<i64> = tx
        .query_row(
            "SELECT at FROM change_feed ORDER BY seq LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if oldest.is_some_and(|at| at < cutoff) {
        let through: Option<i64> = tx.query_row(
            "SELECT max(seq) FROM change_feed WHERE at < ?1",
            params![cutoff],
            |row| row.get(0),
        )?;
        if let Some(through) = through {
            tx.execute("DELETE FROM change_feed WHERE seq <= ?1", params![through])?;
            tx.execute(
                "UPDATE feed_state SET pruned_through = max(pruned_through, ?1) WHERE id = 1",
                params![through],
            )?;
        }
    }
    tx.execute("DELETE FROM command_results WHERE at < ?1", params![cutoff])?;
    Ok(())
}

fn kept_outcome(tx: &Transaction, id: &str) -> Result<Option<Outcome>, TaskError> {
    let kept: Option<String> = tx
        .query_row(
            "SELECT outcome FROM command_results WHERE client_change_id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    kept.map(|text| {
        let mut outcome: Outcome =
            serde_json::from_str(&text).map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
        outcome.replayed = true;
        Ok(outcome)
    })
    .transpose()
}

/// The rows the triggers noted, read as they are now, in `FED_TABLES`
/// order; the notes are cleared.
fn drain_capture(tx: &Transaction) -> Result<Vec<FeedRow>, TaskError> {
    let mut rows = Vec::new();
    for (table, key) in FED_TABLES {
        let mut stmt =
            tx.prepare_cached("SELECT key FROM feed_capture WHERE tbl = ?1 ORDER BY key")?;
        let keys = stmt
            .query_map(params![*table], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        if keys.is_empty() {
            continue;
        }
        let select = row_select(tx, table, key)?;
        for key in keys {
            let row: Option<String> = tx
                .query_row(&select, params![key], |row| row.get(0))
                .optional()?;
            rows.push(FeedRow {
                table: (*table).into(),
                key: serde_json::from_str(&key)
                    .map_err(|e| TaskError::InvalidCommand(e.to_string()))?,
                row: row
                    .map(|text| serde_json::from_str(&text))
                    .transpose()
                    .map_err(|e| TaskError::InvalidCommand(e.to_string()))?,
            });
        }
    }
    tx.execute("DELETE FROM feed_capture", ())?;
    Ok(rows)
}

/// `SELECT json_object(...)` of one row of `table` by its key, given as the
/// JSON array the triggers wrote. Blob columns (an image's bytes) are left
/// out: copies fetch images on their own (ADR 0020).
pub(crate) fn row_select(tx: &Transaction, table: &str, key: &[&str]) -> Result<String, TaskError> {
    let matches: Vec<String> = key
        .iter()
        .enumerate()
        .map(|(i, c)| format!("\"{c}\" = json_extract(?1, '$[{i}]')"))
        .collect();
    Ok(format!(
        "SELECT {} FROM \"{table}\" WHERE {}",
        row_values(tx, table)?,
        matches.join(" AND ")
    ))
}

/// Every column of `table` but blobs, in order: what the feed and a
/// Snapshot carry of a row.
pub(crate) fn row_columns(tx: &Transaction, table: &str) -> Result<Vec<String>, TaskError> {
    let mut stmt = tx.prepare_cached(
        "SELECT name FROM pragma_table_info(?1) WHERE upper(type) <> 'BLOB' ORDER BY cid",
    )?;
    let columns = stmt
        .query_map(params![table], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(columns)
}

/// `json_object(...)` of every column of `table` but blobs.
pub(crate) fn row_values(tx: &Transaction, table: &str) -> Result<String, TaskError> {
    let pairs: Vec<String> = row_columns(tx, table)?
        .iter()
        .map(|c| format!("'{c}', \"{c}\""))
        .collect();
    Ok(format!("json_object({})", pairs.join(", ")))
}

/// The tables a Snapshot holds (ADR 0020), parents first, with their keys:
/// every fed table but the Account's settings, which a Restore keeps.
pub(crate) fn snapshot_tables() -> Vec<(&'static str, &'static [&'static str])> {
    FED_TABLES
        .iter()
        // The Account's settings and its Overwritten Versions outlast a
        // Restore: what was kept aside stays where it can be brought back.
        .filter(|(name, _)| !matches!(*name, "account_settings" | "overwritten_versions"))
        .copied()
        .collect()
}

/// `mark_feed_restored` inside a transaction the caller holds.
pub(crate) fn mark_restored_in(
    tx: &Transaction,
    store: &TaskStore,
    now: i64,
) -> Result<i64, TaskError> {
    let seq = append(tx, now, "restore", None, store, &[])?;
    tx.execute(
        "UPDATE feed_state SET restored_at = ?1 WHERE id = 1",
        params![seq],
    )?;
    Ok(seq)
}

fn append(
    tx: &Transaction,
    now: i64,
    command: &str,
    client_change_id: Option<&str>,
    store: &TaskStore,
    rows: &[FeedRow],
) -> Result<i64, TaskError> {
    let seq = feed_state(tx)?.last_seq + 1;
    let rows = serde_json::to_string(rows).map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
    tx.execute(
        "INSERT INTO change_feed (seq, at, command, client_change_id, interface, rows)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            seq,
            now,
            command,
            client_change_id,
            store.interface().as_str(),
            rows
        ],
    )?;
    tx.execute(
        "UPDATE feed_state SET last_seq = ?1 WHERE id = 1",
        params![seq],
    )?;
    Ok(seq)
}

/// A name `TaskStore::run_fed` takes for its feed entry: 1–60 characters.
pub fn is_fed_name(name: &str) -> bool {
    (1..=60).contains(&name.chars().count())
}
