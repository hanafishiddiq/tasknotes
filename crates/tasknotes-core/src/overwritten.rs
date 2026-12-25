//! Edits made while Offline (batch 6, Ticket 07, ADR 0021): the edit made
//! last by the clock wins, field by field, and the value it replaced is
//! kept as an **Overwritten Version** the person can bring back.
//!
//! - **Field clocks.** Every field a person can edit has a clock in
//!   `field_clocks`: when it was last edited (the writer's clock), by whom,
//!   and in which feed entry. Triggers stamp it while a command runs, from
//!   the edit's time and writer the command put in `feed_state`, so every
//!   writer (a device, the CLI, MCP, a Bulk Change) stamps it the same way.
//! - **A device's change** names the fields it changed, against what the
//!   device read ([`FieldEdit`], worked out by the Device Copy), and when it
//!   was made. The Account runs it on today's data and then decides each
//!   field it touched alone: a field someone else edited after the device
//!   read it is a meeting of two edits, and the later by the clock wins; a
//!   field the device did not mean to change is put back. The Device Copy
//!   runs the same decision to predict it.
//! - **Exceptions.** Private always wins; order and settings follow the
//!   clock with no Overwritten Version; tags merge one by one; the CLI and
//!   MCP keep their revision check (they send no edit time).
//!
//! AI interfaces never read Overwritten Versions: every read and command
//! here is the person's own.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::db::{OptionalExtension, Transaction, params};
use crate::tasks::{TaskError, TaskStore};

/// How one field meets an edit it did not see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    /// The later by the clock wins; the other is kept as an Overwritten
    /// Version.
    Kept,
    /// The later by the clock wins and nothing is kept: order, settings and
    /// a Task's Also In Lists.
    Quiet,
    /// Making a Note private always wins; opening it again wins only when
    /// the change read it after it was made private (ADR 0021).
    Private,
}

/// One editable field of a table: the columns that change together.
struct Group {
    table: &'static str,
    field: &'static str,
    columns: &'static [&'static str],
    policy: Policy,
}

const fn group(
    table: &'static str,
    field: &'static str,
    columns: &'static [&'static str],
    policy: Policy,
) -> Group {
    Group {
        table,
        field,
        columns,
        policy,
    }
}

/// Every field with a clock. A Task's status, progress and Won't Do are one
/// field, as they change together; so are a Note's text and its title.
const GROUPS: &[Group] = &[
    group("tasks", "title", &["title"], Policy::Kept),
    group("tasks", "description", &["description"], Policy::Kept),
    group(
        "tasks",
        "status",
        &[
            "status",
            "progress",
            "wont_do",
            "wont_do_from",
            "previous_incomplete_progress",
        ],
        Policy::Kept,
    ),
    group("tasks", "priority", &["priority"], Policy::Kept),
    group("tasks", "difficulty", &["difficulty"], Policy::Kept),
    group("tasks", "nextStep", &["next_step"], Policy::Kept),
    group("tasks", "listId", &["list_id"], Policy::Kept),
    group("tasks", "dueDate", &["due_date"], Policy::Kept),
    group("tasks", "removed", &["removed_at"], Policy::Kept),
    group("tasks", "position", &["position"], Policy::Quiet),
    group("notes", "markdown", &["markdown", "title"], Policy::Kept),
    group("notes", "folderId", &["folder_id"], Policy::Kept),
    group("notes", "pinned", &["pinned"], Policy::Kept),
    group("notes", "private", &["exclude_from_ai"], Policy::Private),
    group("notes", "removed", &["removed_at"], Policy::Kept),
    group("lists", "name", &["name"], Policy::Kept),
    group("lists", "parentId", &["parent_id"], Policy::Kept),
    group("lists", "position", &["position"], Policy::Quiet),
    group("lists", "icon", &["icon"], Policy::Kept),
    group("lists", "color", &["color"], Policy::Kept),
    group("lists", "removed", &["removed_at"], Policy::Kept),
    group("note_folders", "name", &["name", "name_fold"], Policy::Kept),
    group("note_folders", "parentId", &["parent_id"], Policy::Kept),
    group("note_folders", "position", &["position"], Policy::Quiet),
    group("note_folders", "icon", &["icon"], Policy::Kept),
    group("note_folders", "color", &["color"], Policy::Kept),
    group("note_folders", "removed", &["removed_at"], Policy::Kept),
    group("task_subtasks", "text", &["text"], Policy::Kept),
    group("task_subtasks", "done", &["done"], Policy::Kept),
    group("task_subtasks", "position", &["position"], Policy::Quiet),
    group("task_subtasks", "removed", &["removed_at"], Policy::Kept),
    group("task_note_links", "linked", &["unlinked_at"], Policy::Kept),
    group("task_list_links", "shown", &["unlinked_at"], Policy::Quiet),
    group("task_list_links", "position", &["position"], Policy::Quiet),
    group(
        "account_settings",
        "timeZone",
        &["time_zone"],
        Policy::Quiet,
    ),
    group(
        "view_sorts",
        "sort",
        &["sort", "custom_kept"],
        Policy::Quiet,
    ),
];

/// Tags merge one by one: a Tag on a Task is the field `tag:<name>` of the
/// Task, and makes no Overwritten Version.
const TAG_PREFIX: &str = "tag:";

/// The tables whose rows have field clocks, with their keys.
fn key_of(table: &str) -> Option<&'static [&'static str]> {
    crate::commands::FED_TABLES
        .iter()
        .find(|(name, _)| *name == table)
        .map(|(_, key)| *key)
        .filter(|_| GROUPS.iter().any(|g| g.table == table))
}

/// What the window calls a table's items.
fn kind_of(table: &str) -> &'static str {
    match table {
        "tasks" => "task",
        "notes" => "note",
        "lists" => "list",
        "note_folders" => "note_folder",
        "task_subtasks" => "subtask",
        "task_note_links" => "link",
        "task_list_links" => "also_in",
        "account_settings" => "settings",
        "view_sorts" => "view_sort",
        _ => "new",
    }
}

/// One field a device's change changed, against what the device read: its
/// table, the row's key (as the feed names it), the field and its new
/// value (the field's columns; for a Tag, whether the Task has it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldEdit {
    pub table: String,
    pub key: Value,
    pub field: String,
    pub value: Value,
}

/// What a device's change leaves for the person to be told once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "notice", rename_all = "snake_case")]
pub enum Notice {
    /// The device's own edit of this field lost to a later one; it is kept
    /// as an Overwritten Version.
    Overwritten {
        kind: String,
        id: String,
        field: String,
    },
    /// The change went into an item Removed elsewhere, which stays Removed.
    KeptInRemoved { kind: String, id: String },
    /// A List or Note Folder took the next free name among its siblings.
    Renamed {
        kind: String,
        id: String,
        name: String,
    },
}

/// One Overwritten Version, as the person's window lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverwrittenVersion {
    pub id: String,
    /// `task`, `note`, `list`, `note_folder`, `subtask`, `link`, or `new`
    /// for a whole change kept after a Restore.
    pub kind: String,
    pub item_id: String,
    pub field: String,
    /// The field's columns as they were, or for `new` the change itself.
    pub value: Value,
    /// When it was edited, by the writer's clock.
    pub edited_at: i64,
    pub writer: String,
    pub writer_name: String,
    pub overwritten_at: i64,
    pub dismissed_at: Option<i64>,
    /// What the item is called now (a Task's title, a List's name), if it
    /// is still there and may be shown.
    pub item_title: Option<String>,
}

/// The person's choice about one Overwritten Version.
#[derive(Debug, Clone, Deserialize)]
pub struct OverwrittenId {
    pub id: String,
}

/// A device's change, as the Account (or the Device Copy predicting it)
/// decides it.
#[derive(Debug, Clone)]
pub(crate) struct DeviceEdit {
    pub edited_at: i64,
    pub read_revision: i64,
    pub fields: Vec<FieldEdit>,
    pub keep: bool,
    pub writer: String,
    pub writer_name: String,
}

/// Schema v35: field clocks, Overwritten Versions, and the edit's time and
/// writer a command gives its triggers. Both new tables are fed, so every
/// Device Copy can decide as the Account does.
pub(crate) fn migrate_v35(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(
        "ALTER TABLE feed_state ADD COLUMN edit_at INTEGER;
         ALTER TABLE feed_state ADD COLUMN writer TEXT;
         ALTER TABLE feed_state ADD COLUMN writer_name TEXT;
         CREATE TABLE field_clocks (
             tbl TEXT NOT NULL CHECK (length(tbl) BETWEEN 1 AND 40),
             item TEXT NOT NULL,
             field TEXT NOT NULL CHECK (length(field) BETWEEN 1 AND 60),
             edited_at INTEGER NOT NULL,
             writer TEXT NOT NULL,
             writer_name TEXT NOT NULL,
             seq INTEGER NOT NULL,
             PRIMARY KEY (tbl, item, field)
         ) WITHOUT ROWID;
         CREATE TABLE overwritten_versions (
             id TEXT PRIMARY KEY NOT NULL,
             tbl TEXT NOT NULL CHECK (length(tbl) <= 40),
             item TEXT NOT NULL,
             field TEXT NOT NULL CHECK (length(field) BETWEEN 1 AND 60),
             value TEXT NOT NULL,
             edited_at INTEGER NOT NULL,
             writer TEXT NOT NULL,
             writer_name TEXT NOT NULL,
             overwritten_at INTEGER NOT NULL,
             dismissed_at INTEGER
         );
         CREATE INDEX overwritten_versions_order
             ON overwritten_versions(overwritten_at DESC, id DESC);",
    )?;
    crate::commands::add_capture_triggers(migration, "field_clocks")?;
    crate::commands::add_capture_triggers(migration, "overwritten_versions")?;
    migration.execute_batch(&clock_triggers())?;
    crate::db::set_schema_version(migration, 35)?;
    Ok(())
}

/// The name of every clock trigger, for the feed's coverage check.
pub(crate) fn clock_trigger_names() -> Vec<String> {
    let mut names = vec!["clock_stamp".to_owned()];
    names.extend(clocked_tables().iter().map(|t| format!("clock_{t}")));
    names.push("clock_task_list_links_new".into());
    for event in ["insert", "update", "delete"] {
        names.push(format!("clock_task_tags_{event}"));
    }
    names
}

/// The tables with fields, each once, in the order of `GROUPS`.
fn clocked_tables() -> Vec<&'static str> {
    let mut tables: Vec<&'static str> = Vec::new();
    for g in GROUPS {
        if !tables.contains(&g.table) {
            tables.push(g.table);
        }
    }
    tables
}

/// The triggers that stamp a field's clock when a command changes it. Each
/// names the fields it changed to one view, `clock_stamp`, whose single
/// trigger stamps them: the schema stays small, since every connection
/// parses all of it (a read on the Mac opens one).
fn clock_triggers() -> String {
    let when = "(SELECT capturing FROM feed_state WHERE id = 1)";
    let item = |table: &str, row: &str| {
        let key = key_of(table).unwrap_or(&["id"]);
        let parts: Vec<String> = key.iter().map(|c| format!("{row}.\"{c}\"")).collect();
        format!("json_array({})", parts.join(", "))
    };
    // Two statements, not an upsert: an upsert's conflict clause would
    // override the feed's own `INSERT OR IGNORE` in the triggers it fires.
    let mut sql = String::from(
        "CREATE VIEW clock_stamp (tbl, item, field) AS SELECT NULL, NULL, NULL WHERE 0;
         CREATE TRIGGER clock_stamp INSTEAD OF INSERT ON clock_stamp BEGIN
             INSERT OR IGNORE INTO field_clocks
                 (tbl, item, field, edited_at, writer, writer_name, seq)
             SELECT NEW.tbl, NEW.item, NEW.field, 0, '', '', 0;
             UPDATE field_clocks SET
                 (edited_at, writer, writer_name, seq) = (SELECT coalesce(edit_at, 0),
                     coalesce(writer, ''), coalesce(writer_name, ''), last_seq + 1
                     FROM feed_state WHERE id = 1)
             WHERE tbl = NEW.tbl AND item = NEW.item AND field = NEW.field;
         END;\n",
    );
    for table in clocked_tables() {
        let row = item(table, "NEW");
        let stamps: Vec<String> = GROUPS
            .iter()
            .filter(|g| g.table == table)
            .map(|g| {
                let changed: Vec<String> = g
                    .columns
                    .iter()
                    .map(|c| format!("OLD.\"{c}\" IS NOT NEW.\"{c}\""))
                    .collect();
                format!(
                    "INSERT INTO clock_stamp SELECT '{table}', {row}, '{}' WHERE {};",
                    g.field,
                    changed.join(" OR ")
                )
            })
            .collect();
        sql.push_str(&format!(
            "CREATE TRIGGER clock_{table} AFTER UPDATE ON {table} WHEN {when} BEGIN {} END;\n",
            stamps.join(" ")
        ));
    }
    sql.push_str(&format!(
        "CREATE TRIGGER clock_task_list_links_new AFTER INSERT ON task_list_links WHEN {when}
         BEGIN INSERT INTO clock_stamp VALUES ('task_list_links', {}, 'shown'); END;\n",
        item("task_list_links", "NEW"),
    ));
    let tag = |row: &str| {
        format!(
            "INSERT INTO clock_stamp VALUES
                 ('tasks', json_array({row}.task_id), '{TAG_PREFIX}' || {row}.tag_name);"
        )
    };
    sql.push_str(&format!(
        "CREATE TRIGGER clock_task_tags_insert AFTER INSERT ON task_tags WHEN {when}
         BEGIN {} END;
         CREATE TRIGGER clock_task_tags_delete AFTER DELETE ON task_tags WHEN {when}
         BEGIN {} END;
         CREATE TRIGGER clock_task_tags_update AFTER UPDATE ON task_tags
         WHEN {when} AND (OLD.task_id IS NOT NEW.task_id OR OLD.tag_name IS NOT NEW.tag_name)
         BEGIN {} {} END;\n",
        tag("NEW"),
        tag("OLD"),
        tag("OLD"),
        tag("NEW"),
    ));
    sql
}

/// Gives the triggers the time and writer of the edit about to run.
pub(crate) fn set_edit(
    tx: &Transaction,
    edited_at: i64,
    writer: &str,
    writer_name: &str,
) -> Result<(), TaskError> {
    tx.execute(
        "UPDATE feed_state SET edit_at = ?1, writer = ?2, writer_name = ?3 WHERE id = 1",
        params![edited_at, writer, writer_name],
    )?;
    Ok(())
}

/// Who a store writes as: a device (by the id its changes carry), an Agent
/// Key, or the interface itself.
pub(crate) fn writer_of(
    store: &TaskStore,
    client_change_id: Option<&str>,
    device_name: Option<&str>,
) -> (String, String) {
    if let Some(key) = store.agent_key() {
        return (format!("agent_key:{key}"), key.to_owned());
    }
    let interface = store.interface();
    let device = client_change_id
        .filter(|_| interface.is_persons_own())
        .and_then(|id| id.split_once(':'))
        .map(|(device, _)| device)
        .filter(|device| !device.is_empty());
    let label = match interface {
        crate::audit::Interface::Desktop => "Mac",
        crate::audit::Interface::Web => "Website",
        crate::audit::Interface::Cli => "CLI",
        crate::audit::Interface::Mcp => "MCP",
    };
    let name = device_name
        .map(|name| {
            name.chars()
                .filter(|c| !c.is_control())
                .take(100)
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| label.to_owned());
    match device {
        Some(device) => (format!("device:{device}"), name),
        None => (interface.as_str().to_owned(), label.to_owned()),
    }
}

// --- Rows and fields -------------------------------------------------------

/// One row of `table` by its feed key, every column but blobs, as JSON.
fn read_row(tx: &Transaction, table: &str, key: &Value) -> Result<Option<Value>, TaskError> {
    let keys = key_of(table).ok_or_else(|| unknown(table))?;
    let select = crate::commands::row_select(tx, table, keys)?;
    let text: Option<String> = tx
        .query_row(&select, params![key.to_string()], |row| row.get(0))
        .optional()?;
    text.map(|t| serde_json::from_str(&t).map_err(|e| TaskError::InvalidCommand(e.to_string())))
        .transpose()
}

fn unknown(table: &str) -> TaskError {
    TaskError::InvalidCommand(format!("{table} has no editable fields"))
}

/// A field's columns from a row, as one JSON object.
fn columns_of(group: &Group, row: &Value) -> Value {
    let mut out = Map::new();
    for column in group.columns {
        out.insert((*column).to_owned(), row[*column].clone());
    }
    Value::Object(out)
}

fn group_of(table: &str, field: &str) -> Option<&'static Group> {
    GROUPS.iter().find(|g| g.table == table && g.field == field)
}

/// The fields that differ between a row before and after a change: what a
/// Device Copy sends with a change, and what the Account decides. Only a
/// Device Copy works them out, so the Account's build has no such code.
#[cfg(not(durable_object))]
pub(crate) fn changed_fields(
    table: &str,
    key: &Value,
    before: Option<&Value>,
    after: Option<&Value>,
) -> Vec<FieldEdit> {
    if table == "task_tags" {
        // A Tag added or taken off: the Task's field `tag:<name>`.
        let (row, present) = match (before, after) {
            (None, Some(row)) => (row, true),
            (Some(row), None) => (row, false),
            _ => return Vec::new(),
        };
        let (Some(task), Some(name)) = (row["task_id"].as_str(), row["tag_name"].as_str()) else {
            return Vec::new();
        };
        return vec![FieldEdit {
            table: "tasks".into(),
            key: json!([task]),
            field: format!("{TAG_PREFIX}{name}"),
            value: json!(present),
        }];
    }
    let (Some(before), Some(after)) = (before, after) else {
        if table == "task_list_links"
            && let (None, Some(after)) = (before, after)
        {
            return vec![FieldEdit {
                table: table.into(),
                key: key.clone(),
                field: "shown".into(),
                value: json!({"unlinked_at": after["unlinked_at"]}),
            }];
        }
        return Vec::new();
    };
    GROUPS
        .iter()
        .filter(|g| g.table == table)
        .filter(|g| g.columns.iter().any(|c| before[*c] != after[*c]))
        .map(|g| FieldEdit {
            table: table.into(),
            key: key.clone(),
            field: g.field.into(),
            value: columns_of(g, after),
        })
        .collect()
}

/// A field's clock.
#[derive(Debug, Clone)]
struct Clock {
    edited_at: i64,
    writer: String,
    writer_name: String,
    seq: i64,
}

fn read_clocks(
    tx: &Transaction,
    table: &str,
    item: &str,
) -> Result<BTreeMap<String, Clock>, TaskError> {
    let mut statement = tx.prepare_cached(
        "SELECT field, edited_at, writer, writer_name, seq FROM field_clocks
         WHERE tbl = ?1 AND item = ?2",
    )?;
    let rows = statement
        .query_map(params![table, item], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Clock {
                    edited_at: row.get(1)?,
                    writer: row.get(2)?,
                    writer_name: row.get(3)?,
                    seq: row.get(4)?,
                },
            ))
        })?
        .collect::<crate::db::Result<Vec<_>>>()?;
    Ok(rows.into_iter().collect())
}

/// Puts a field's clock back as it was before a change touched it.
fn put_clock(
    tx: &Transaction,
    table: &str,
    item: &str,
    field: &str,
    clock: Option<&Clock>,
) -> Result<(), TaskError> {
    match clock {
        None => {
            tx.execute(
                "DELETE FROM field_clocks WHERE tbl = ?1 AND item = ?2 AND field = ?3",
                params![table, item, field],
            )?;
        }
        Some(c) => {
            // Not an upsert nor a replace: see `clock_triggers`, and a
            // Device Copy notes a row an update changes, not one replaced.
            tx.execute(
                "INSERT OR IGNORE INTO field_clocks
                     (tbl, item, field, edited_at, writer, writer_name, seq)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    table,
                    item,
                    field,
                    c.edited_at,
                    c.writer,
                    c.writer_name,
                    c.seq
                ],
            )?;
            tx.execute(
                "UPDATE field_clocks SET edited_at = ?4, writer = ?5, writer_name = ?6, seq = ?7
                 WHERE tbl = ?1 AND item = ?2 AND field = ?3",
                params![
                    table,
                    item,
                    field,
                    c.edited_at,
                    c.writer,
                    c.writer_name,
                    c.seq
                ],
            )?;
        }
    }
    Ok(())
}

/// Writes a field's columns back from `row`.
fn put_columns(tx: &Transaction, group: &Group, key: &Value, row: &Value) -> Result<(), TaskError> {
    let keys = key_of(group.table).ok_or_else(|| unknown(group.table))?;
    let sets: Vec<String> = group
        .columns
        .iter()
        .map(|c| format!("\"{c}\" = json_extract(?1, '$.\"{c}\"')"))
        .collect();
    let matches: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(i, c)| format!("\"{c}\" = json_extract(?2, '$[{i}]')"))
        .collect();
    tx.execute(
        &format!(
            "UPDATE \"{}\" SET {} WHERE {}",
            group.table,
            sets.join(", "),
            matches.join(" AND ")
        ),
        params![row.to_string(), key.to_string()],
    )?;
    Ok(())
}

/// Who wrote a kept value, and when.
struct By<'a> {
    edited_at: i64,
    writer: &'a str,
    writer_name: &'a str,
}

fn keep_version(
    tx: &Transaction,
    table: &str,
    item: &str,
    field: &str,
    value: &Value,
    by: By,
    now: i64,
) -> Result<String, TaskError> {
    let id = crate::ids::new_id();
    tx.execute(
        "INSERT INTO overwritten_versions
             (id, tbl, item, field, value, edited_at, writer, writer_name, overwritten_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            table,
            item,
            field,
            value.to_string(),
            by.edited_at,
            by.writer,
            by.writer_name,
            now
        ],
    )?;
    Ok(id)
}

// --- A device's change -----------------------------------------------------

/// The table a command's `expectedRevision` names, and its row's key.
fn revision_target(command: &str, args: &Value) -> Option<(&'static str, Value)> {
    let table = match command {
        "update_task"
        | "patch_task"
        | "change_task"
        | "record_progress"
        | "update_task_details"
        | "patch_task_details"
        | "move_task"
        | "reorder_task"
        | "show_task_in"
        | "hide_task_from"
        | "set_task_removed" => "tasks",
        "update_note" | "move_note" | "set_note_removed" => "notes",
        "rename_list" | "reorder_list" | "place_list" | "move_list" | "set_list_removed"
        | "set_list_style" => "lists",
        "rename_note_folder"
        | "move_note_folder"
        | "place_note_folder"
        | "reorder_note_folder"
        | "set_note_folder_removed"
        | "set_note_folder_style" => "note_folders",
        "update_subtask" | "move_subtask" | "remove_subtask" | "restore_subtask" => "task_subtasks",
        "set_time_zone" => return Some(("account_settings", json!([1]))),
        _ => return None,
    };
    let id = args["id"].as_str()?;
    Some((table, json!([id])))
}

/// Whether a command sets an item's Removed itself.
fn sets_removed(command: &str) -> bool {
    matches!(
        command,
        "set_task_removed"
            | "set_note_removed"
            | "set_list_removed"
            | "set_note_folder_removed"
            | "remove_subtask"
            | "restore_subtask"
    )
}

/// What a device's change read is now its revision: the clock decides each
/// field instead of refusing the whole change.
fn rebase(tx: &Transaction, command: &str, args: &mut Value) -> Result<(), TaskError> {
    let Some((table, key)) = revision_target(command, args) else {
        return Ok(());
    };
    if args.get("expectedRevision").is_none_or(Value::is_null) {
        return Ok(());
    }
    let Some(row) = read_row(tx, table, &key)? else {
        return Ok(());
    };
    if let Some(revision) = row.get("revision").filter(|r| r.is_i64()) {
        args["expectedRevision"] = revision.clone();
    }
    Ok(())
}

/// An item put back in view for the length of one change, because it was
/// Removed after the device read it (ADR 0021): the edit applies, and the
/// item stays Removed.
struct Unhidden {
    table: &'static str,
    id: String,
    removed_at: i64,
    clock: Option<Clock>,
}

/// The items a change may name, with the Lists and folders above them.
fn named_items(
    tx: &Transaction,
    command: &str,
    args: &Value,
    fields: &[FieldEdit],
) -> Vec<(&'static str, String)> {
    fn push(items: &mut Vec<(&'static str, String)>, table: &'static str, id: Option<&str>) {
        if let Some(id) = id
            && !items.iter().any(|(t, i)| *t == table && i == id)
        {
            items.push((table, id.to_owned()));
        }
    }
    let mut items: Vec<(&'static str, String)> = Vec::new();
    for edit in fields {
        let table = match edit.table.as_str() {
            "tasks" => "tasks",
            "notes" => "notes",
            "lists" => "lists",
            "note_folders" => "note_folders",
            "task_subtasks" => "task_subtasks",
            _ => continue,
        };
        push(&mut items, table, edit.key[0].as_str());
    }
    if let Some((table, key)) = revision_target(command, args) {
        push(&mut items, table, key[0].as_str());
    }
    match command {
        "create_task" | "move_task" => push(&mut items, "lists", args["listId"].as_str()),
        "create_sub_list" => push(&mut items, "lists", args["parentId"].as_str()),
        "create_note" | "move_note" => push(&mut items, "note_folders", args["folderId"].as_str()),
        "create_note_folder" => push(&mut items, "note_folders", args["parentId"].as_str()),
        "add_subtask" | "link_note" => push(&mut items, "tasks", args["taskId"].as_str()),
        _ => {}
    }
    if command == "link_note" {
        push(&mut items, "notes", args["noteId"].as_str());
    }
    // A Subtask's Task, a Task's List, and every List or folder above.
    let mut at = 0;
    while at < items.len() {
        let (table, id) = items[at].clone();
        let parent: Option<(&'static str, &str)> = match table {
            "task_subtasks" => Some(("tasks", "SELECT task_id FROM task_subtasks WHERE id = ?1")),
            "tasks" => Some(("lists", "SELECT list_id FROM tasks WHERE id = ?1")),
            "lists" => Some(("lists", "SELECT parent_id FROM lists WHERE id = ?1")),
            "notes" => Some(("note_folders", "SELECT folder_id FROM notes WHERE id = ?1")),
            "note_folders" => Some((
                "note_folders",
                "SELECT parent_id FROM note_folders WHERE id = ?1",
            )),
            _ => None,
        };
        if let Some((parent_table, sql)) = parent
            && let Ok(Some(Some(parent))) = tx
                .query_row(sql, params![id], |row| row.get::<_, Option<String>>(0))
                .optional()
            && items.len() < 64
        {
            push(&mut items, parent_table, Some(&parent));
        }
        at += 1;
    }
    items
}

/// Puts back in view, for this change, each named item that was Removed
/// after the device read it.
fn unhide(
    tx: &Transaction,
    command: &str,
    args: &Value,
    edit: &DeviceEdit,
) -> Result<Vec<Unhidden>, TaskError> {
    if sets_removed(command) {
        return Ok(Vec::new());
    }
    let mut unhidden = Vec::new();
    for (table, id) in named_items(tx, command, args, &edit.fields) {
        let removed_at: Option<i64> = tx
            .query_row(
                &format!("SELECT removed_at FROM {table} WHERE id = ?1"),
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let Some(removed_at) = removed_at else {
            continue;
        };
        let item = json!([id]).to_string();
        let clock = read_clocks(tx, table, &item)?.remove("removed");
        let after_read = clock
            .as_ref()
            .is_some_and(|c| c.seq > edit.read_revision && c.writer != edit.writer);
        if !after_read {
            continue;
        }
        // A name taken meanwhile by a sibling in view: it stays hidden, and
        // the change meets the Removed item as it would have.
        let shown = tx.execute(
            &format!("UPDATE {table} SET removed_at = NULL WHERE id = ?1"),
            params![id],
        );
        if shown.is_err() {
            continue;
        }
        unhidden.push(Unhidden {
            table,
            id,
            removed_at,
            clock,
        });
    }
    Ok(unhidden)
}

fn rehide(tx: &Transaction, unhidden: &[Unhidden]) -> Result<(), TaskError> {
    for item in unhidden.iter().rev() {
        tx.execute(
            &format!("UPDATE {} SET removed_at = ?2 WHERE id = ?1", item.table),
            params![item.id, item.removed_at],
        )?;
        let key = json!([item.id]).to_string();
        put_clock(tx, item.table, &key, "removed", item.clock.as_ref())?;
    }
    Ok(())
}

/// Gives a List or Note Folder a device made or renamed the next free name
/// among its siblings ("Work 2"), when another took it meanwhile.
fn free_name(
    tx: &Transaction,
    command: &str,
    args: &mut Value,
) -> Result<Option<(&'static str, String)>, TaskError> {
    let (table, parent) = match command {
        "create_list" => ("lists", None),
        "create_sub_list" => ("lists", args["parentId"].as_str().map(str::to_owned)),
        "rename_list" => ("lists", parent_of(tx, "lists", args)?),
        "create_note_folder" => ("note_folders", args["parentId"].as_str().map(str::to_owned)),
        "rename_note_folder" => ("note_folders", parent_of(tx, "note_folders", args)?),
        _ => return Ok(None),
    };
    let Some(wanted) = args["name"].as_str().map(|n| n.trim().to_owned()) else {
        return Ok(None);
    };
    let me = args["id"].as_str().unwrap_or_default().to_owned();
    let taken = |name: &str| -> Result<bool, TaskError> {
        let sql = if table == "lists" {
            "SELECT count(*) FROM lists WHERE removed_at IS NULL AND id <> ?3
               AND coalesce(parent_id, '') = coalesce(?1, '') AND name = ?2 COLLATE NOCASE"
        } else {
            "SELECT count(*) FROM note_folders WHERE removed_at IS NULL AND id <> ?3
               AND coalesce(parent_id, '') = coalesce(?1, '') AND name_fold = ?2"
        };
        let compared = if table == "lists" {
            name.to_owned()
        } else {
            crate::text_fold::fold(name)
        };
        let n: i64 = tx.query_row(sql, params![parent, compared, me], |row| row.get(0))?;
        Ok(n > 0)
    };
    if wanted.is_empty() || !taken(&wanted)? {
        return Ok(None);
    }
    for n in 2..1000 {
        let suffix = format!(" {n}");
        let base: String = wanted
            .chars()
            .take(100usize.saturating_sub(suffix.chars().count()))
            .collect();
        let name = format!("{}{suffix}", base.trim_end());
        if !taken(&name)? {
            args["name"] = json!(name);
            return Ok(Some((table, name)));
        }
    }
    Ok(None)
}

fn parent_of(tx: &Transaction, table: &str, args: &Value) -> Result<Option<String>, TaskError> {
    let Some(id) = args["id"].as_str() else {
        return Ok(None);
    };
    Ok(tx
        .query_row(
            &format!("SELECT parent_id FROM {table} WHERE id = ?1"),
            params![id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// What the rows a device's change touches held before it ran.
struct Before {
    rows: Vec<(String, Value, Value)>,
    clocks: BTreeMap<(String, String), BTreeMap<String, Clock>>,
    tags: BTreeMap<String, BTreeSet<String>>,
    tag_rows: BTreeMap<String, Value>,
}

fn read_before(tx: &Transaction, fields: &[FieldEdit]) -> Result<Before, TaskError> {
    let mut before = Before {
        rows: Vec::new(),
        clocks: BTreeMap::new(),
        tags: BTreeMap::new(),
        tag_rows: BTreeMap::new(),
    };
    for edit in fields {
        if key_of(&edit.table).is_none() {
            continue;
        }
        let item = edit.key.to_string();
        if before
            .clocks
            .contains_key(&(edit.table.clone(), item.clone()))
        {
            continue;
        }
        before.clocks.insert(
            (edit.table.clone(), item.clone()),
            read_clocks(tx, &edit.table, &item)?,
        );
        if let Some(row) = read_row(tx, &edit.table, &edit.key)? {
            before
                .rows
                .push((edit.table.clone(), edit.key.clone(), row));
        }
        if edit.table == "tasks"
            && let Some(task) = edit.key[0].as_str()
        {
            let tags = task_tags(tx, task)?;
            for name in &tags {
                if let Some(row) = tx
                    .query_row(
                        "SELECT json_object('name', name, 'fold', fold) FROM tags WHERE name = ?1",
                        params![name],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?
                {
                    before.tag_rows.insert(
                        name.clone(),
                        serde_json::from_str(&row)
                            .map_err(|e| TaskError::InvalidCommand(e.to_string()))?,
                    );
                }
            }
            before.tags.insert(task.to_owned(), tags);
        }
    }
    Ok(before)
}

fn task_tags(tx: &Transaction, task: &str) -> Result<BTreeSet<String>, TaskError> {
    let mut statement = tx.prepare_cached("SELECT tag_name FROM task_tags WHERE task_id = ?1")?;
    let names = statement
        .query_map(params![task], |row| row.get::<_, String>(0))?
        .collect::<crate::db::Result<BTreeSet<_>>>()?;
    Ok(names)
}

/// Whether the device meant to change this field.
fn intended(edit: &DeviceEdit, table: &str, key: &Value, field: &str) -> bool {
    edit.fields.iter().any(|f| {
        f.table == table
            && f.key == *key
            && (f.field == field
                || (field.starts_with(TAG_PREFIX) && f.field.eq_ignore_ascii_case(field)))
    })
}

/// Whether the field was edited by someone else after the device read it.
fn met(clock: Option<&Clock>, edit: &DeviceEdit) -> bool {
    clock.is_some_and(|c| c.seq > edit.read_revision && c.writer != edit.writer)
}

/// Decides every field the change touched (see the module).
fn decide(
    tx: &Transaction,
    edit: &DeviceEdit,
    before: &Before,
    now: i64,
    notices: &mut Vec<Notice>,
) -> Result<(), TaskError> {
    for (table, key, old) in &before.rows {
        let item = key.to_string();
        let empty = BTreeMap::new();
        let clocks = before
            .clocks
            .get(&(table.clone(), item.clone()))
            .unwrap_or(&empty);
        let Some(new) = read_row(tx, table, key)? else {
            continue;
        };
        for g in GROUPS.iter().filter(|g| g.table == table) {
            if g.columns.iter().all(|c| old[*c] == new[*c]) {
                continue;
            }
            let clock = clocks.get(g.field);
            if !intended(edit, table, key, g.field) {
                put_columns(tx, g, key, old)?;
                put_clock(tx, table, &item, g.field, clock)?;
                continue;
            }
            if !met(clock, edit) {
                continue;
            }
            let clock = clock.expect("met only with a clock");
            let wins = match g.policy {
                Policy::Private => new["exclude_from_ai"] == json!(1),
                _ => edit.edited_at > clock.edited_at,
            };
            if wins {
                if g.policy != Policy::Quiet {
                    keep_version(
                        tx,
                        table,
                        &item,
                        g.field,
                        &columns_of(g, old),
                        By {
                            edited_at: clock.edited_at,
                            writer: &clock.writer,
                            writer_name: &clock.writer_name,
                        },
                        now,
                    )?;
                }
            } else {
                put_columns(tx, g, key, old)?;
                put_clock(tx, table, &item, g.field, Some(clock))?;
                if g.policy != Policy::Quiet {
                    keep_version(
                        tx,
                        table,
                        &item,
                        g.field,
                        &columns_of(g, &new),
                        By {
                            edited_at: edit.edited_at,
                            writer: &edit.writer,
                            writer_name: &edit.writer_name,
                        },
                        now,
                    )?;
                    notices.push(Notice::Overwritten {
                        kind: kind_of(table).into(),
                        id: key[0].as_str().unwrap_or_default().into(),
                        field: g.field.into(),
                    });
                }
            }
        }
        if table == "tasks"
            && let (Some(task), Some(old_tags)) = (
                key[0].as_str(),
                key[0].as_str().and_then(|t| before.tags.get(t)),
            )
        {
            let new_tags = task_tags(tx, task)?;
            for name in old_tags.symmetric_difference(&new_tags) {
                let field = format!("{TAG_PREFIX}{name}");
                let clock = clocks.get(&field);
                let keep = intended(edit, table, key, &field)
                    && (!met(clock, edit) || clock.is_some_and(|c| edit.edited_at > c.edited_at));
                if keep {
                    continue;
                }
                if old_tags.contains(name) {
                    if let Some(tag) = before.tag_rows.get(name) {
                        tx.execute(
                            "INSERT OR IGNORE INTO tags (name, fold) VALUES (?1, ?2)",
                            params![tag["name"].as_str(), tag["fold"].as_str()],
                        )?;
                    }
                    tx.execute(
                        "INSERT OR IGNORE INTO task_tags (task_id, tag_name) VALUES (?1, ?2)",
                        params![task, name],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM task_tags WHERE task_id = ?1 AND tag_name = ?2",
                        params![task, name],
                    )?;
                }
                put_clock(tx, table, &item, &field, clock)?;
            }
        }
    }
    Ok(())
}

/// Keeps every field of a change read before a Restore as an Overwritten
/// Version instead of applying it; a change that only created something,
/// or changed only fields that keep no version, is kept whole, to be made
/// again.
fn keep_whole(
    tx: &Transaction,
    command: &str,
    args: &Value,
    edit: &DeviceEdit,
    now: i64,
) -> Result<Value, TaskError> {
    // Fields that keep no version of their own (Tags, order, "also in"):
    // a change of only those is kept whole too, so none goes without a way
    // back.
    let kept_alone = |field: &FieldEdit| {
        let quiet = group_of(&field.table, &field.field).is_some_and(|g| g.policy == Policy::Quiet)
            || field.field.starts_with(TAG_PREFIX);
        !quiet && key_of(&field.table).is_some()
    };
    let mut kept = 0;
    if !edit.fields.iter().any(kept_alone) {
        keep_version(
            tx,
            "",
            "",
            "new",
            &json!({"command": command, "args": args}),
            By {
                edited_at: edit.edited_at,
                writer: &edit.writer,
                writer_name: &edit.writer_name,
            },
            now,
        )?;
        kept += 1;
    }
    for field in edit.fields.iter().filter(|f| kept_alone(f)) {
        keep_version(
            tx,
            &field.table,
            &field.key.to_string(),
            &field.field,
            &field.value,
            By {
                edited_at: edit.edited_at,
                writer: &edit.writer,
                writer_name: &edit.writer_name,
            },
            now,
        )?;
        kept += 1;
    }
    Ok(json!({"keptAsOverwritten": kept}))
}

/// Runs a device's change by the clock rule (see the module), inside the
/// command's transaction. `Err` is the core's refusal, as for any command.
pub(crate) fn run_device(
    store: &TaskStore,
    tx: &Transaction,
    command: &str,
    mut args: Value,
    edit: &DeviceEdit,
    now: i64,
    notices: &mut Vec<Notice>,
) -> Result<Value, TaskError> {
    if edit.keep {
        return keep_whole(tx, command, &args, edit, now);
    }
    let renamed = free_name(tx, command, &mut args)?;
    let unhidden = unhide(tx, command, &args, edit)?;
    let deciding = !edit.fields.is_empty();
    if deciding {
        rebase(tx, command, &mut args)?;
    }
    let before = if deciding {
        Some(read_before(tx, &edit.fields)?)
    } else {
        None
    };
    let call = crate::commands::parse(command, args.clone());
    let mut answer = call.and_then(|call| call(store));
    if deciding
        && let Err(error) = &answer
        && error.code() == "unchanged"
    {
        // Someone else made the same change: nothing is left to do.
        answer = Ok(Value::Null);
    }
    if answer.is_ok()
        && let Some(before) = &before
    {
        decide(tx, edit, before, now, notices)?;
    }
    rehide(tx, &unhidden)?;
    if let Ok(result) = &answer {
        for item in &unhidden {
            notices.push(Notice::KeptInRemoved {
                kind: kind_of(item.table).into(),
                id: item.id.clone(),
            });
        }
        if let Some((table, name)) = renamed {
            let id = result["id"]
                .as_str()
                .or_else(|| args["id"].as_str())
                .unwrap_or_default();
            notices.push(Notice::Renamed {
                kind: kind_of(table).into(),
                id: id.into(),
                name,
            });
        }
    }
    answer
}

// --- The person's Overwritten Versions ------------------------------------

const VERSION_COLUMNS: &str = "id, tbl, item, field, value, edited_at, writer, writer_name, \
                               overwritten_at, dismissed_at";

/// An `overwritten_versions` row, in `VERSION_COLUMNS` order.
type VersionRow = (
    String,
    String,
    String,
    String,
    String,
    i64,
    String,
    String,
    i64,
    Option<i64>,
);

fn read_version(row: &crate::db::Row<'_>) -> crate::db::Result<VersionRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

/// What an item is called now, for the list.
fn item_title(tx: &Transaction, table: &str, key: &Value) -> Result<Option<String>, TaskError> {
    let Some(id) = key[0].as_str() else {
        return Ok(None);
    };
    let sql = match table {
        "tasks" => "SELECT title FROM tasks WHERE id = ?1",
        "notes" => "SELECT title FROM notes WHERE id = ?1",
        "lists" => "SELECT name FROM lists WHERE id = ?1",
        "note_folders" => "SELECT name FROM note_folders WHERE id = ?1",
        "task_subtasks" => "SELECT text FROM task_subtasks WHERE id = ?1",
        "task_note_links" => {
            "SELECT t.title || ' · ' || n.title FROM task_note_links l
             JOIN tasks t ON t.id = l.task_id JOIN notes n ON n.id = l.note_id WHERE l.id = ?1"
        }
        "task_list_links" => "SELECT title FROM tasks WHERE id = ?1",
        _ => return Ok(None),
    };
    Ok(tx
        .query_row(sql, params![id], |row| row.get::<_, String>(0))
        .optional()?)
}

impl TaskStore {
    /// The Overwritten Versions, newest first: those not dismissed, or with
    /// `dismissed` every one. The person's own windows only.
    pub fn list_overwritten(&self, dismissed: bool) -> Result<Vec<OverwrittenVersion>, TaskError> {
        self.require_persons_own()?;
        let conn = self.connect()?;
        let tx = conn.transaction()?;
        let mut statement = tx.prepare(&format!(
            "SELECT {VERSION_COLUMNS} FROM overwritten_versions
             WHERE ?1 OR dismissed_at IS NULL
             ORDER BY overwritten_at DESC, id DESC LIMIT 500"
        ))?;
        let rows = statement
            .query_map(params![dismissed], read_version)?
            .collect::<crate::db::Result<Vec<_>>>()?;
        drop(statement);
        let mut out = Vec::with_capacity(rows.len());
        for (id, table, item, field, value, edited_at, writer, writer_name, at, dismissed_at) in
            rows
        {
            let key: Value = serde_json::from_str(&item).unwrap_or(Value::Null);
            out.push(OverwrittenVersion {
                id,
                kind: kind_of(&table).into(),
                item_id: key[0].as_str().unwrap_or_default().into(),
                item_title: item_title(&tx, &table, &key)?,
                field,
                value: serde_json::from_str(&value).unwrap_or(Value::Null),
                edited_at,
                writer,
                writer_name,
                overwritten_at: at,
                dismissed_at,
            });
        }
        Ok(out)
    }

    /// How many Overwritten Versions are not dismissed.
    pub fn count_overwritten(&self) -> Result<i64, TaskError> {
        self.require_persons_own()?;
        Ok(self.connect()?.query_row(
            "SELECT count(*) FROM overwritten_versions WHERE dismissed_at IS NULL",
            params![],
            |row| row.get(0),
        )?)
    }

    /// Hides one Overwritten Version, or with `dismissed` false shows it
    /// again. Nothing is deleted.
    pub fn dismiss_overwritten(&self, id: &str, dismissed: bool) -> Result<Value, TaskError> {
        self.require_persons_own()?;
        let now = crate::tasks::current_millis()?;
        self.write(|tx| {
            let changed = tx.execute(
                "UPDATE overwritten_versions SET dismissed_at = CASE WHEN ?2 THEN ?3 END
                 WHERE id = ?1 AND (dismissed_at IS NULL) = ?2",
                params![id, dismissed, now],
            )?;
            if changed == 0 {
                let exists: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM overwritten_versions WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()?;
                return Err(if exists.is_some() {
                    TaskError::RemovedUnchanged
                } else {
                    TaskError::OverwrittenNotFound
                });
            }
            Ok(json!({"id": id, "dismissed": dismissed}))
        })
    }

    /// Brings an Overwritten Version back: a new edit made now, through the
    /// same rules as any edit. The value it replaces is kept as an
    /// Overwritten Version in turn, and the one brought back is dismissed.
    pub fn bring_back_overwritten(&self, id: &str) -> Result<Value, TaskError> {
        self.require_persons_own()?;
        let now = crate::tasks::current_millis()?;
        self.write(|tx| {
            let found = tx
                .query_row(
                    &format!("SELECT {VERSION_COLUMNS} FROM overwritten_versions WHERE id = ?1"),
                    params![id],
                    read_version,
                )
                .optional()?
                .ok_or(TaskError::OverwrittenNotFound)?;
            let (_, table, item, field, value, ..) = found;
            let value: Value = serde_json::from_str(&value)
                .map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
            if field == "new" {
                let command = value["command"].as_str().unwrap_or_default().to_owned();
                if !crate::commands::COMMANDS.contains(&command.as_str())
                    || is_version_command(&command)
                {
                    return Err(TaskError::InvalidCommand(format!(
                        "Cannot bring back {command:?}"
                    )));
                }
                crate::commands::parse(&command, value["args"].clone())?(self)?;
            } else {
                let key: Value = serde_json::from_str(&item)
                    .map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
                let group = group_of(&table, &field).ok_or_else(|| unknown(&table))?;
                let current = read_row(tx, &table, &key)?.ok_or(TaskError::OverwrittenNotFound)?;
                let clock = read_clocks(tx, &table, &item)?.remove(&field);
                let (edited_at, writer, writer_name) = clock
                    .map(|c| (c.edited_at, c.writer, c.writer_name))
                    .unwrap_or_else(|| (0, String::new(), String::new()));
                if columns_of(group, &current) != value {
                    keep_version(
                        tx,
                        &table,
                        &item,
                        &field,
                        &columns_of(group, &current),
                        By {
                            edited_at,
                            writer: &writer,
                            writer_name: &writer_name,
                        },
                        now,
                    )?;
                    set_back(self, tx, group, &key, &value, now)?;
                }
            }
            tx.execute(
                "UPDATE overwritten_versions SET dismissed_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            Ok(json!({"id": id, "broughtBack": true}))
        })
    }
}

fn is_version_command(command: &str) -> bool {
    matches!(
        command,
        "bring_back_overwritten" | "dismiss_overwritten" | "undismiss_overwritten"
    )
}

/// Sets a field back to `value`: through the core's own command where its
/// rules matter (a move, a name, Removed), or as the columns it held.
fn set_back(
    store: &TaskStore,
    tx: &Transaction,
    group: &Group,
    key: &Value,
    value: &Value,
    now: i64,
) -> Result<(), TaskError> {
    let id = key[0].clone();
    let revision = read_row(tx, group.table, key)?
        .map(|row| row["revision"].clone())
        .unwrap_or(Value::Null);
    let removed = !value["removed_at"].is_null();
    let unlinked = !value["unlinked_at"].is_null();
    let command = match (group.table, group.field) {
        ("tasks", "listId") => Some((
            "move_task",
            json!({"id": id, "expectedRevision": revision, "listId": value["list_id"]}),
        )),
        ("lists", "parentId") => Some((
            "move_list",
            json!({"id": id, "expectedRevision": revision, "parentId": value["parent_id"]}),
        )),
        ("note_folders", "parentId") => Some((
            "move_note_folder",
            json!({"id": id, "expectedRevision": revision, "parentId": value["parent_id"]}),
        )),
        ("notes", "folderId") => Some((
            "move_note",
            json!({"id": id, "expectedRevision": revision, "folderId": value["folder_id"]}),
        )),
        ("lists", "name") => Some((
            "rename_list",
            json!({"id": id, "expectedRevision": revision, "name": value["name"]}),
        )),
        ("note_folders", "name") => Some((
            "rename_note_folder",
            json!({"id": id, "expectedRevision": revision, "name": value["name"]}),
        )),
        ("tasks", "removed") => Some((
            "set_task_removed",
            json!({"id": id, "expectedRevision": revision, "removed": removed}),
        )),
        ("notes", "removed") => Some((
            "set_note_removed",
            json!({"id": id, "expectedRevision": revision, "removed": removed}),
        )),
        ("lists", "removed") => Some((
            "set_list_removed",
            json!({"id": id, "expectedRevision": revision, "removed": removed}),
        )),
        ("note_folders", "removed") => Some((
            "set_note_folder_removed",
            json!({"id": id, "expectedRevision": revision, "removed": removed}),
        )),
        ("task_subtasks", "removed") => Some((
            if removed {
                "remove_subtask"
            } else {
                "restore_subtask"
            },
            json!({"id": id, "expectedRevision": revision}),
        )),
        ("task_note_links", "linked") => Some((
            if unlinked {
                "unlink_note"
            } else {
                "restore_link"
            },
            json!({"linkId": id}),
        )),
        _ => None,
    };
    if let Some((command, args)) = command {
        crate::commands::parse(command, args)?(store)?;
        return Ok(());
    }
    put_columns(tx, group, key, value)?;
    if group.table != "account_settings" && group.table != "view_sorts" {
        let keys = key_of(group.table).ok_or_else(|| unknown(group.table))?;
        if keys == ["id"]
            && read_row(tx, group.table, key)?.is_some_and(|r| r.get("revision").is_some())
        {
            tx.execute(
                &format!(
                    "UPDATE \"{}\" SET revision = revision + 1, updated_at = ?2 WHERE id = ?1",
                    group.table
                ),
                params![id.as_str(), now],
            )?;
        }
    }
    // A new edit made now: in the item's history like any other.
    if let (Some(action), Some(entity)) = (set_back_action(group), id.as_str()) {
        let revision = read_row(tx, group.table, key)?.and_then(|row| row["revision"].as_i64());
        store.audit_applied(tx, action, entity, revision)?;
    }
    Ok(())
}

/// The Audit Entry a field set back as its columns is recorded under: the
/// action its own command records. Settings and a sort have none.
fn set_back_action(group: &Group) -> Option<crate::audit::AuditAction> {
    use crate::audit::AuditAction as A;
    Some(match (group.table, group.field) {
        ("tasks", "position") | ("task_list_links", _) => A::TaskReorder,
        ("tasks", _) => A::TaskUpdate,
        ("notes", "pinned") => A::NotePin,
        ("notes", "private") => A::NotePrivacy,
        ("notes", _) => A::NoteUpdate,
        ("lists", "position") => A::ListReorder,
        ("lists", _) => A::ListStyle,
        ("note_folders", "position") => A::FolderReorder,
        ("note_folders", _) => A::FolderStyle,
        ("task_subtasks", "position") => A::SubtaskMove,
        ("task_subtasks", _) => A::SubtaskUpdate,
        _ => return None,
    })
}
