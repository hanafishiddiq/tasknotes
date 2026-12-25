//! Snapshots (ADR 0020): what replaces file Backups online, where a Durable
//! Object refuses the statements `backup.rs` is built on.
//!
//! A [`Snapshot`] is one consistent read of every fed table but the
//! Account's settings: each row as the change feed writes it (every column
//! but image bytes), in key order, plus the list of images whose bytes live
//! in R2. The Worker stores it in R2 as JSON and keeps 7 daily, 4 weekly
//! and 3 monthly Daily ones, the 10 newest Manual ones and every
//! Pre-restore one ([`to_prune`]).
//!
//! It goes back in one of two ways, each a single transaction:
//! - [`TaskStore::load_snapshot_into_empty`]: into an Account with no rows,
//!   every row exactly as it was, revisions and Audit Entries included. This
//!   is how the pre-Account data moves in (Ticket 03).
//! - [`TaskStore::restore_snapshot`]: over an Account in use, under the
//!   glossary's Restore rules (`restore_rules`), as a file restore does.
//!   The live rows are set aside in `restore_live_<table>` tables for the
//!   rules to read, since a Durable Object cannot attach a second database,
//!   and dropped before the transaction commits.
//!
//! Both take the current schema only. A Snapshot taken under an older one
//! is first brought forward through the migrations a file Backup gets
//! ([`Snapshot::brought_forward`], or [`bring_forward_on_durable_object`]
//! in the Worker), so kept Snapshots stay restorable (batch 6, Ticket 08).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::calendar::TimeZone;
use crate::db::{Transaction, params};
use crate::task_images::TaskImage;
use crate::tasks::{SCHEMA_VERSION, TaskError, TaskStore, current_millis};

pub const SNAPSHOT_FORMAT: &str = "tasknotes-snapshot";
pub const SNAPSHOT_FORMAT_VERSION: u32 = 1;
/// The first schema a Snapshot was ever taken under (batch 6, Ticket 01).
/// One taken under any schema from here to the current one can be brought
/// forward ([`Snapshot::brought_forward`]).
pub const OLDEST_SNAPSHOT_SCHEMA: i64 = 33;
/// Rows bound in one statement while loading: one JSON array each.
const LOAD_CHUNK: usize = 200;
/// Where a restore sets the live rows aside.
const LIVE: &str = "restore_live_";

/// One database's rows at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: String,
    pub format_version: u32,
    pub schema_version: i64,
    pub taken_at: i64,
    /// Parents before the rows that point to them.
    pub tables: Vec<SnapshotTable>,
    /// Every image the rows refer to; its bytes are in R2 under its id.
    pub images: Vec<TaskImage>,
}

impl Snapshot {
    /// This Snapshot under the current schema, brought forward by the same
    /// migrations a file Backup gets (ADR 0020, review 2026-12-11): its
    /// schema is built again in an empty database, its rows load there as
    /// they were, the later migrations run over them, and the result is
    /// read back, still dated when it was taken. A current one is returned
    /// as it is. Native: in memory; a Durable Object uses
    /// [`bring_forward_on_durable_object`] in an empty one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn brought_forward(&self) -> Result<Snapshot, TaskError> {
        if self.is_current()? {
            return Ok(self.clone());
        }
        let mut conn = crate::db::Connection::open_in_memory()?;
        bring_forward_in(&mut conn, self)
    }

    /// Whether this Snapshot is under the current schema; refused when no
    /// schema this core knows took it.
    pub fn is_current(&self) -> Result<bool, TaskError> {
        if self.format != SNAPSHOT_FORMAT
            || self.format_version != SNAPSHOT_FORMAT_VERSION
            || !(OLDEST_SNAPSHOT_SCHEMA..=SCHEMA_VERSION).contains(&self.schema_version)
        {
            return Err(TaskError::SnapshotNotUsable);
        }
        Ok(self.schema_version == SCHEMA_VERSION)
    }
}

/// [`Snapshot::brought_forward`] in the Durable Object whose storage this
/// is, which must hold nothing: the Worker gives it a new one, since an
/// Account's own database cannot hold a second schema. It all runs in one
/// transaction that is always rolled back, so the Account's rows are never
/// stored there, even when the object stops halfway.
#[cfg(durable_object)]
pub fn bring_forward_on_durable_object(
    storage: wasm_bindgen::JsValue,
    snapshot: &Snapshot,
) -> Result<Snapshot, TaskError> {
    if snapshot.is_current()? {
        return Ok(snapshot.clone());
    }
    let db = crate::db::Database::from_storage(storage);
    let mut conn = db.connect()?;
    db.in_transaction_sync(|| bring_forward_in(&mut conn, snapshot), true)
}

/// Builds `snapshot`'s schema in the empty database `conn`, loads its rows,
/// migrates them to the current schema and reads them back.
#[cfg_attr(browser, allow(dead_code))]
fn bring_forward_in(
    conn: &mut crate::db::Connection,
    snapshot: &Snapshot,
) -> Result<Snapshot, TaskError> {
    snapshot.is_current()?;
    if crate::db::schema_version(conn)? != 0 {
        return Err(TaskError::InvalidCommand(
            "a Snapshot is brought forward only in an empty database".into(),
        ));
    }
    crate::tasks::migrate_to(conn, snapshot.schema_version)?;
    let tx = conn.transaction()?;
    // Exactly the tables a Snapshot held under that schema, each once, in
    // any order (rows load with their keys deferred). A later migration that
    // drops or renames one of them fails `tests/older_snapshots.rs` first.
    let mut expected = Vec::new();
    for (name, _) in crate::commands::snapshot_tables() {
        if tx.has_table(name)? {
            expected.push(name);
        }
    }
    let mut named: Vec<&str> = snapshot.tables.iter().map(|t| t.name.as_str()).collect();
    expected.sort_unstable();
    named.sort_unstable();
    if named != expected {
        return Err(TaskError::SnapshotNotUsable);
    }
    tx.defer_foreign_keys()?;
    load_all(&tx, snapshot)?;
    tx.commit()?;
    crate::tasks::migrate(conn)?;
    let tx = conn.transaction()?;
    let current = read_snapshot(&tx, snapshot.taken_at)?;
    tx.commit()?;
    Ok(current)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotTable {
    pub name: String,
    /// One JSON object per row, in primary-key order.
    pub rows: Vec<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotKind {
    Daily,
    Manual,
    PreRestore,
}

impl SnapshotKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Manual => "manual",
            Self::PreRestore => "pre_restore",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Daily, Self::Manual, Self::PreRestore]
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// A stored Snapshot as the Worker lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotEntry {
    pub id: String,
    pub kind: SnapshotKind,
    pub taken_at: i64,
    /// Its size as stored, in bytes, once the Worker lists it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

impl SnapshotEntry {
    /// A new Snapshot's entry: its id is `<taken_at, 13 digits>-<kind>-<uuid>`,
    /// so ids sort by time and say what they are.
    pub fn new(kind: SnapshotKind, taken_at: i64) -> Self {
        Self {
            id: format!("{taken_at:013}-{}-{}", kind.as_str(), Uuid::new_v4()),
            kind,
            taken_at,
            size_bytes: None,
        }
    }

    /// This entry with its stored size.
    pub fn with_size(self, size_bytes: u64) -> Self {
        Self {
            size_bytes: Some(size_bytes),
            ..self
        }
    }

    /// The entry an id names, if it is one `new` makes.
    pub fn parse(id: &str) -> Option<Self> {
        let (time, rest) = id.split_once('-')?;
        let (kind, uuid) = rest.split_once('-')?;
        let well_formed = time.len() == 13
            && time.bytes().all(|b| b.is_ascii_digit())
            && Uuid::parse_str(uuid).is_ok_and(|u| u.hyphenated().to_string() == uuid);
        if !well_formed {
            return None;
        }
        Some(Self {
            id: id.to_owned(),
            kind: SnapshotKind::parse(kind)?,
            taken_at: time.parse().ok()?,
            size_bytes: None,
        })
    }
}

/// The ids of the Snapshots retention no longer keeps: Daily ones beyond 7
/// daily, 4 weekly and 3 monthly on the Account's calendar, Manual ones
/// beyond the 10 newest. Pre-restore ones are never pruned.
pub fn to_prune(entries: &[SnapshotEntry], zone: &TimeZone) -> Vec<String> {
    let mut pruned = Vec::new();
    let mut daily: Vec<&SnapshotEntry> = entries
        .iter()
        .filter(|e| e.kind == SnapshotKind::Daily)
        .collect();
    daily.sort_by_key(|e| (e.taken_at, e.id.clone()));
    let times: Vec<i64> = daily.iter().map(|e| e.taken_at).collect();
    for (entry, keep) in daily.iter().zip(crate::backup::retained(&times, zone)) {
        if !keep {
            pruned.push(entry.id.clone());
        }
    }
    let mut manual: Vec<&SnapshotEntry> = entries
        .iter()
        .filter(|e| e.kind == SnapshotKind::Manual)
        .collect();
    manual.sort_by_key(|e| std::cmp::Reverse((e.taken_at, e.id.clone())));
    pruned.extend(
        manual
            .iter()
            .skip(crate::backup::MANUAL_KEPT)
            .map(|e| e.id.clone()),
    );
    pruned
}

/// Whether today, on the Account's calendar, still lacks a Daily Snapshot.
pub fn daily_due(entries: &[SnapshotEntry], now_ms: i64, zone: &TimeZone) -> bool {
    let today = zone.day_of(now_ms);
    !entries
        .iter()
        .any(|e| e.kind == SnapshotKind::Daily && zone.day_of(e.taken_at) == today)
}

impl TaskStore {
    /// A Snapshot of everything, private Notes included: only the person's
    /// own device (and the Worker on its behalf) takes one.
    pub fn take_snapshot(&self) -> Result<Snapshot, TaskError> {
        self.require_persons_own()?;
        let taken_at = current_millis()?;
        let conn = self.connect()?;
        // One read transaction: the whole Snapshot is one state.
        let tx = conn.transaction()?;
        let snapshot = read_snapshot(&tx, taken_at)?;
        tx.commit()?;
        Ok(snapshot)
    }

    /// Loads `snapshot` into this database, which holds no rows: every row
    /// as it was, nothing replayed, no revision changed (ADR 0020, moving the
    /// pre-Account data). Every copy rebuilds afterwards.
    pub fn load_snapshot_into_empty(&self, snapshot: &Snapshot) -> Result<(), TaskError> {
        self.require_persons_own()?;
        let now = current_millis()?;
        self.write(|tx| {
            check_usable(tx, snapshot)?;
            for (name, _) in crate::commands::snapshot_tables() {
                let rows: i64 =
                    tx.query_row(&format!("SELECT count(*) FROM {name}"), params![], |row| {
                        row.get(0)
                    })?;
                if rows > 0 {
                    return Err(TaskError::AccountNotEmpty);
                }
            }
            tx.defer_foreign_keys()?;
            load_all(tx, snapshot)?;
            crate::commands::mark_restored_in(tx, self, now)?;
            Ok(())
        })
    }

    /// Whether `snapshot` could be restored over this Account, checked
    /// before the Pre-restore Snapshot is kept, so a refused restore leaves
    /// none behind.
    pub fn check_restorable(&self, snapshot: &Snapshot) -> Result<(), TaskError> {
        if !self.interface().may_restore() {
            return Err(TaskError::RestoreNotAllowed);
        }
        let conn = self.connect()?;
        let tx = conn.transaction()?;
        check_usable(&tx, snapshot)
    }

    /// Restores `snapshot` (named `snapshot_id` in the Audit Entry) over this
    /// Account in one transaction, under the glossary's Restore rules: Audit
    /// Entries since it are kept, a Note private now stays private, a
    /// decided Bulk Change stays decided, every changed row gets a new
    /// revision, and every copy rebuilds. The caller takes the Pre-restore
    /// Snapshot first. The desktop and the CLI may; an AI agent may not.
    pub fn restore_snapshot(
        &self,
        snapshot: &Snapshot,
        snapshot_id: &str,
    ) -> Result<i64, TaskError> {
        if !self.interface().may_restore() {
            return Err(TaskError::RestoreNotAllowed);
        }
        let now = current_millis()?;
        let epoch = Uuid::new_v4().to_string();
        let tables = crate::commands::snapshot_tables();
        let seq = self.write(|tx| {
            check_usable(tx, snapshot)?;
            for (name, _) in &tables {
                tx.execute_batch(&format!(
                    "CREATE TABLE {LIVE}{name} AS SELECT * FROM {name};"
                ))?;
            }
            // Audit Entries and Pomodoro sessions refuse deletes; for this
            // one transaction their rows are replaced, never lost (the live
            // ones are carried over below).
            let guards = append_only_triggers(tx)?;
            for (name, _) in &guards {
                tx.execute_batch(&format!("DROP TRIGGER {name};"))?;
            }
            tx.defer_foreign_keys()?;
            for (name, _) in tables.iter().rev() {
                delete_all(tx, name)?;
            }
            load_all(tx, snapshot)?;
            // A file keeps its images' bytes; images are never deleted, so
            // every one the Snapshot names is among the live ones.
            tx.execute(
                &format!(
                    "UPDATE task_images SET bytes = (SELECT l.bytes FROM {LIVE}task_images AS l
                                                     WHERE l.id = task_images.id)
                     WHERE bytes IS NULL"
                ),
                params![],
            )?;
            crate::restore_rules::carry_audit_entries(tx, LIVE)?;
            crate::restore_rules::keep_what_must_survive(tx, LIVE)?;
            crate::audit::record_restore(tx, self, snapshot_id)?;
            tx.execute(
                "UPDATE database_epoch SET epoch = ?1 WHERE id = 1",
                params![epoch],
            )?;
            let seq = crate::commands::mark_restored_in(tx, self, now)?;
            for (_, sql) in &guards {
                tx.execute_batch(sql)?;
            }
            for (name, _) in &tables {
                tx.execute_batch(&format!("DROP TABLE {LIVE}{name};"))?;
            }
            Ok(seq)
        })?;
        *self.epoch() = epoch;
        Ok(seq)
    }
}

/// The format, its version, this core's schema and exactly the tables a
/// Snapshot holds, each once: anything else is refused before a row moves.
fn check_usable(tx: &Transaction, snapshot: &Snapshot) -> Result<(), TaskError> {
    let expected: Vec<&str> = crate::commands::snapshot_tables()
        .iter()
        .map(|(name, _)| *name)
        .collect();
    let named: Vec<&str> = snapshot.tables.iter().map(|t| t.name.as_str()).collect();
    if snapshot.format != SNAPSHOT_FORMAT
        || snapshot.format_version != SNAPSHOT_FORMAT_VERSION
        || snapshot.schema_version != crate::db::schema_version(tx)?
        || named != expected
    {
        return Err(TaskError::SnapshotNotUsable);
    }
    Ok(())
}

/// Every Snapshot table's rows and the images, as `tx` sees them.
fn read_snapshot(tx: &Transaction, taken_at: i64) -> Result<Snapshot, TaskError> {
    let schema_version = crate::db::schema_version(tx)?;
    let mut tables = Vec::new();
    for (name, key) in crate::commands::snapshot_tables() {
        let values = crate::commands::row_values(tx, name)?;
        let mut statement = tx.prepare(&format!(
            "SELECT {values} FROM {name} ORDER BY {}",
            key.join(", ")
        ))?;
        let texts = statement
            .query_map(params![], |row| row.get::<_, String>(0))?
            .collect::<crate::db::Result<Vec<_>>>()?;
        let rows = texts
            .iter()
            .map(|text| serde_json::from_str(text))
            .collect::<Result<Vec<Value>, _>>()
            .map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
        tables.push(SnapshotTable {
            name: name.to_owned(),
            rows,
        });
    }
    let images = crate::task_images::list_in(tx)?;
    Ok(Snapshot {
        format: SNAPSHOT_FORMAT.into(),
        format_version: SNAPSHOT_FORMAT_VERSION,
        schema_version,
        taken_at,
        tables,
        images,
    })
}

/// Every table's rows, parents first; keys are checked at commit.
fn load_all(tx: &Transaction, snapshot: &Snapshot) -> Result<(), TaskError> {
    for table in &snapshot.tables {
        let columns = crate::commands::row_columns(tx, &table.name)?;
        for row in &table.rows {
            let fits = row.as_object().is_some_and(|o| {
                o.len() == columns.len() && columns.iter().all(|c| o.contains_key(c))
            });
            if !fits {
                return Err(TaskError::SnapshotNotUsable);
            }
        }
        let select: Vec<String> = columns
            .iter()
            .map(|c| format!("json_extract(value, '$.\"{c}\"')"))
            .collect();
        let sql = format!(
            "INSERT INTO {} ({}) SELECT {} FROM json_each(?1) ORDER BY key",
            table.name,
            columns.join(", "),
            select.join(", ")
        );
        for chunk in table.rows.chunks(LOAD_CHUNK) {
            let json = serde_json::to_string(chunk)
                .map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
            tx.execute(&sql, params![json])?;
        }
    }
    Ok(())
}

/// Deletes every row of `table`, and what indexes it. A List or Note Folder holds others of its
/// kind, whose key refuses a parent's delete at once (`ON DELETE RESTRICT`
/// is never deferred): the innermost go first.
fn delete_all(tx: &Transaction, table: &str) -> Result<(), TaskError> {
    if matches!(table, "lists" | "note_folders") {
        while tx.execute(
            &format!(
                "DELETE FROM {table} WHERE id NOT IN
                   (SELECT parent_id FROM {table} WHERE parent_id IS NOT NULL)"
            ),
            params![],
        )? > 0
        {}
    } else {
        tx.execute(&format!("DELETE FROM {table}"), params![])?;
    }
    // Progress Entries are never deleted, so their search index has no
    // delete trigger: it is emptied with them, and refilled by the insert
    // trigger as the Snapshot's entries go in.
    if table == "progress_entries" {
        tx.execute("DELETE FROM progress_fts", params![])?;
    }
    Ok(())
}

/// The triggers that keep Audit Entries and Pomodoro sessions append-only,
/// with the SQL that creates them again.
pub(crate) fn append_only_triggers(tx: &Transaction) -> Result<Vec<(String, String)>, TaskError> {
    let mut statement = tx.prepare(
        "SELECT name, sql FROM sqlite_master
         WHERE type = 'trigger' AND name LIKE '%append_only%' ORDER BY name",
    )?;
    let triggers = statement
        .query_map(params![], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<crate::db::Result<Vec<(String, String)>>>()?;
    Ok(triggers)
}
