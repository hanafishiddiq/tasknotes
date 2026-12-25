//! A Device Copy (batch 6, ADR 0016): one Account's data in a file on the
//! device, which every screen reads, never the network.
//!
//! A person's change runs at once on the copy, through the same core
//! command the Account will run, and waits as a Pending Change until the
//! Account answers. To keep the copy exactly the Account's data plus the
//! Pending Changes on top, the copy notes the row each Pending Change found
//! before it first touched it (`copy_before`). Then:
//! - **Feed entries** (the Account's changes, in order) are applied as data:
//!   the copy first puts back every noted row, so it holds only what the
//!   Account confirmed, writes the entries' rows without re-running any rule,
//!   and replays the Pending Changes still waiting on top.
//! - **A refusal** takes its change out the same way: put back, replay the
//!   others.
//! - **A resync** (`begin_rebuild`) rebuilds the copy from the Account's
//!   rows and replays the Pending Changes on top (ADR 0021): none is
//!   dropped. After a Restore they are kept as Overwritten Versions instead
//!   of applied.
//!
//! Each change carries when it was made (the device's clock corrected by
//! its measured difference from the Account's) and the fields it changed
//! against what the device read (`overwritten`), so the Account decides it
//! field by field by the clock. A replay is decided the same way here.
//!
//! A Pending Change replayed on newer data that the copy now refuses stays
//! waiting, showing nothing, until the Account's own answer, which alone is
//! reported. The ids a change creates
//! come from its `client_change_id` (`ids`), so the copy's guess and the
//! Account's rows agree, and its next changes can name them.
//!
//! The copy's own tables start with `copy_`; the Account never has them.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::audit::{AuditAction, AuditOutcome, Interface};
use crate::commands::{Envelope, FED_TABLES, FeedEntry, FeedRow, Outcome, Refusal, RowsPage};
use crate::db::{OptionalExtension, Transaction, params};
use crate::overwritten::{DeviceEdit, FieldEdit};
use crate::task_images::{AddTaskImage, TaskImage};
use crate::tasks::{TaskError, TaskStore, current_millis};

/// The command name of an image a device uploads: its bytes go to the
/// Worker's image address, which records it as this command (ADR 0020).
pub const IMAGE_COMMAND: &str = "add_stored_task_image";

/// One change the Account has not confirmed yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingChange {
    pub client_change_id: String,
    pub command: String,
    pub args: Value,
    /// The feed sequence the copy held when the change was made.
    pub read_revision: i64,
    pub made_at: i64,
    /// Set once the Account applied it, until the feed brings that entry.
    pub confirmed_seq: Option<i64>,
    /// When it was made, by the device's clock corrected by its difference
    /// from the Account's (ADR 0021).
    #[serde(default)]
    pub edited_at: Option<i64>,
    /// The fields it changed against what the device read.
    #[serde(default)]
    pub fields: Vec<FieldEdit>,
    /// Made before a Restore: kept as Overwritten Versions, not applied.
    #[serde(default)]
    pub keep_as_overwritten: bool,
    /// The device's name, shown with what it wrote.
    #[serde(default)]
    pub device_name: Option<String>,
}

impl PendingChange {
    /// The envelope to send for a command; an image is sent with its bytes
    /// (`image_bytes`) to the image address instead.
    pub fn envelope(&self) -> Envelope {
        Envelope {
            command: self.command.clone(),
            args: self.args.clone(),
            read_revision: self.read_revision,
            client_change_id: self.client_change_id.clone(),
            edited_at: self.edited_at,
            fields: self.fields.clone(),
            device_name: self.device_name.clone(),
            keep_as_overwritten: self.keep_as_overwritten,
        }
    }

    pub fn is_image(&self) -> bool {
        self.command == IMAGE_COMMAND
    }
}

/// What a change did on the copy: the window's answer, as it gets one today.
#[derive(Debug)]
pub struct LocalChange {
    pub client_change_id: String,
    pub answer: Result<Value, TaskError>,
}

/// What became of a change the Account answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Answered {
    /// Applied; the copy keeps showing it.
    Kept,
    /// Refused and taken out of the copy; the window says why.
    Refused {
        command: String,
        args: Value,
        refusal: Refusal,
    },
}

/// What applying feed entries changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    pub last_seq: i64,
    /// Whether any entry came from somewhere else than this device.
    pub outside: bool,
    /// Tasks those entries created, which the window marks as new.
    pub created_tasks: Vec<String>,
    /// Edits of this device's that a later edit from elsewhere overwrote:
    /// the window tells the person once (ADR 0021).
    #[serde(default)]
    pub overwritten: usize,
}

/// What the window asks to learn whether someone else changed the data,
/// with the same answer the desktop's `outside_changes` gives on a file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutsideChanges {
    pub latest: i64,
    pub changed: bool,
    pub created_tasks: Vec<String>,
}

/// One Account's data on this device.
#[derive(Debug, Clone)]
pub struct DeviceCopy {
    store: TaskStore,
    device: String,
    /// Writes to the copy take turns here, inside the process. The window's
    /// change and the sender's or follower's write would otherwise meet in
    /// SQLite's busy handler, whose sleeps (1 to 50 ms) cost a change its
    /// feedback budget. Reads never wait for it.
    writing: std::sync::Arc<std::sync::Mutex<()>>,
    /// The device's clock (the tests fake it).
    clock: DeviceClock,
}

/// The device's clock, in ms since the epoch.
#[derive(Clone)]
struct DeviceClock(std::sync::Arc<dyn Fn() -> i64 + Send + Sync>);

impl std::fmt::Debug for DeviceClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeviceClock")
    }
}

impl DeviceCopy {
    /// Opens (or makes) the copy of Account `account` at `path`. The file is
    /// the Account's alone: the pre-Account database is never one (ADR 0015).
    pub fn open(path: &std::path::Path, account: &str) -> Result<Self, TaskError> {
        Self::open_as(path, account, Interface::Desktop)
    }

    /// As `open`, for the desktop's window or the website (`Web`): its own
    /// name in every Audit Entry the copy writes until the Account's come.
    pub fn open_as(
        path: &std::path::Path,
        account: &str,
        interface: Interface,
    ) -> Result<Self, TaskError> {
        let store = TaskStore::open_as(path, interface)?.acting_account(account)?;
        let device = store.write(|tx| {
            tx.execute_batch(COPY_TABLES)?;
            add_column(tx, "copy_state", "offset_ms", "INTEGER NOT NULL DEFAULT 0")?;
            add_column(tx, "copy_state", "device_name", "TEXT")?;
            add_column(tx, "copy_pending", "edited_at", "INTEGER")?;
            add_column(tx, "copy_pending", "fields", "TEXT NOT NULL DEFAULT '[]'")?;
            add_column(tx, "copy_pending", "keep", "INTEGER NOT NULL DEFAULT 0")?;
            tx.execute(
                "INSERT OR IGNORE INTO copy_state (id, device, account) VALUES (1, ?1, ?2)",
                params![Uuid::new_v4().simple().to_string(), account],
            )?;
            let (device, kept): (String, String) = tx.query_row(
                "SELECT device, account FROM copy_state WHERE id = 1",
                params![],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if kept != account {
                return Err(TaskError::InvalidAccountId);
            }
            // Made again on every open: a migration may have added columns
            // or rebuilt a table, which drops its triggers.
            for (table, key) in FED_TABLES {
                for event in ["insert", "update", "delete"] {
                    tx.execute_batch(&format!("DROP TRIGGER IF EXISTS copy_{table}_{event};"))?;
                }
                tx.execute_batch(&before_triggers(tx, table, key)?)?;
            }
            Ok(device)
        })?;
        Ok(Self {
            store,
            device,
            writing: std::sync::Arc::default(),
            clock: DeviceClock(std::sync::Arc::new(|| current_millis().unwrap_or_default())),
        })
    }

    /// Reads the device's clock from `clock` instead (the tests).
    pub fn with_clock(self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        Self {
            clock: DeviceClock(std::sync::Arc::new(clock)),
            ..self
        }
    }

    /// The device's clock now.
    pub fn now(&self) -> i64 {
        (self.clock.0)()
    }

    /// This device's id: the first part of every change it makes.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The writer the Account names this device's edits by.
    pub fn writer(&self) -> String {
        format!("device:{}", self.device)
    }

    /// How far the Account's clock is ahead of this device's, in ms, as
    /// last measured: what each change's time is corrected by.
    pub fn clock_offset(&self) -> Result<i64, TaskError> {
        self.state("offset_ms")
    }

    /// Keeps a new measure of the Account's clock against this device's.
    pub fn set_clock_offset(&self, offset_ms: i64) -> Result<(), TaskError> {
        let _writing = self.writing();
        self.store.write(|tx| {
            tx.execute(
                "UPDATE copy_state SET offset_ms = ?1 WHERE id = 1",
                params![offset_ms],
            )?;
            Ok(())
        })
    }

    /// The device's name, sent with its changes.
    pub fn set_device_name(&self, name: &str) -> Result<(), TaskError> {
        let _writing = self.writing();
        self.store.write(|tx| {
            tx.execute(
                "UPDATE copy_state SET device_name = ?1 WHERE id = 1",
                params![name],
            )?;
            Ok(())
        })
    }

    /// The turn to write to the copy; a panicked writer left nothing half
    /// done (every write is one transaction), so its poison is ignored.
    fn writing(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The store every read goes to.
    pub fn store(&self) -> &TaskStore {
        &self.store
    }

    /// The feed sequence the copy holds the Account's data at.
    pub fn last_seq(&self) -> Result<i64, TaskError> {
        self.state("last_seq")
    }

    /// Whether the copy has been built from the Account at least once.
    pub fn is_loaded(&self) -> Result<bool, TaskError> {
        Ok(self.state("loaded")? == 1)
    }

    fn state(&self, column: &str) -> Result<i64, TaskError> {
        Ok(self.store.connect()?.query_row(
            &format!("SELECT {column} FROM copy_state WHERE id = 1"),
            params![],
            |row| row.get(0),
        )?)
    }

    /// Runs `command` on the copy at once and keeps it as a Pending Change.
    /// The answer is what the window gets today, a refusal included: a
    /// refused change is still sent, so the Account records the attempt and
    /// decides. Only a command that cannot run at all (unknown, unreadable
    /// arguments, storage) is an `Err` and is not kept.
    pub fn apply_local(&self, command: &str, args: Value) -> Result<LocalChange, TaskError> {
        // Unknown or unreadable: refused before anything is kept.
        drop(crate::commands::parse(command, args.clone())?);
        self.keep(command, args, None)
    }

    /// Adds an image under `id` (a UUID the device chose) as a Pending
    /// Change; its bytes are uploaded under the same id.
    pub fn apply_local_image(
        &self,
        id: &str,
        input: AddTaskImage,
    ) -> Result<LocalChange, TaskError> {
        if Uuid::parse_str(id).is_err() {
            return Err(TaskError::InvalidTaskImage);
        }
        let args = serde_json::json!({
            "id": id, "taskId": input.task_id, "mediaType": input.media_type,
        });
        self.keep(IMAGE_COMMAND, args, Some(input.bytes))
    }

    fn keep(
        &self,
        command: &str,
        args: Value,
        body: Option<Vec<u8>>,
    ) -> Result<LocalChange, TaskError> {
        let _writing = self.writing();
        let client_change_id = format!("{}:{}", self.device, Uuid::new_v4());
        let now = self.now();
        let answer = self.store.in_one_command(|| {
            self.store.write(|tx| {
                let read_revision = last_seq_in(tx)?;
                let offset = state_in(tx, "offset_ms")?;
                tx.execute(
                    "INSERT INTO copy_pending
                       (client_change_id, command, args, body, read_revision, made_at, edited_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        client_change_id,
                        command,
                        args.to_string(),
                        body.clone(),
                        read_revision,
                        now,
                        now.saturating_add(offset)
                    ],
                )?;
                tx.execute("DELETE FROM copy_step", params![])?;
                let answer = self.run_pending(tx, &client_change_id, command, &args, body, None)?;
                // The fields it changed, against what this device read.
                let fields = step_fields(tx)?;
                tx.execute(
                    "UPDATE copy_pending SET fields = ?2 WHERE client_change_id = ?1",
                    params![
                        client_change_id,
                        serde_json::to_string(&fields)
                            .map_err(|e| TaskError::InvalidCommand(e.to_string()))?
                    ],
                )?;
                // Storage failed under the change: nothing is kept or sent.
                if let Err(error) = &answer
                    && matches!(error.code(), "storage_unavailable" | "database_restored")
                {
                    return Err(answer.unwrap_err());
                }
                Ok(answer)
            })
        })?;
        Ok(LocalChange {
            client_change_id,
            answer,
        })
    }

    /// Runs one Pending Change on the copy, noting the rows it touches. What
    /// the change itself answers, a failure included, is the inner result:
    /// its own writes were already rolled back. Only the copy's own
    /// statements fail the outer one.
    fn run_pending(
        &self,
        tx: &Transaction,
        client_change_id: &str,
        command: &str,
        args: &Value,
        body: Option<Vec<u8>>,
        edit: Option<&DeviceEdit>,
    ) -> Result<Result<Value, TaskError>, TaskError> {
        tx.execute(
            "UPDATE copy_state SET capturing = 1 WHERE id = 1",
            params![],
        )?;
        let answer = crate::ids::seeded(client_change_id, || {
            if let Some(edit) = edit
                && command != IMAGE_COMMAND
            {
                // Replayed on newer data: decided as the Account will.
                let now = (self.clock.0)();
                return crate::overwritten::run_device(
                    &self.store,
                    tx,
                    command,
                    args.clone(),
                    edit,
                    now,
                    &mut Vec::new(),
                );
            }
            if command == IMAGE_COMMAND {
                let image: ImageArgs = serde_json::from_value(args.clone())
                    .map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
                let added = self.store.add_task_image_as(
                    &image.id,
                    AddTaskImage {
                        task_id: image.task_id,
                        media_type: image.media_type,
                        bytes: body.unwrap_or_default(),
                    },
                )?;
                serde_json::to_value(added).map_err(|e| TaskError::InvalidCommand(e.to_string()))
            } else {
                crate::commands::parse(command, args.clone())?(&self.store)
            }
        });
        tx.execute(
            "UPDATE copy_state SET capturing = 0 WHERE id = 1",
            params![],
        )?;
        Ok(answer)
    }

    /// Every Pending Change, oldest first: what is still to be sent or
    /// confirmed. Send them in this order, each after the one before was
    /// answered, since a change may name what an earlier one created.
    pub fn pending(&self) -> Result<Vec<PendingChange>, TaskError> {
        let conn = self.store.connect()?;
        let mut statement = conn.prepare(
            "SELECT p.client_change_id, p.command, p.args, p.read_revision, p.made_at,
                    p.confirmed_seq, p.edited_at, p.fields, p.keep, s.device_name
             FROM copy_pending AS p, copy_state AS s ORDER BY p.n",
        )?;
        let rows = statement
            .query_map(params![], |row| {
                Ok((
                    (
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ),
                    (
                        row.get::<_, Option<i64>>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, i64>(8)?,
                        row.get::<_, Option<String>>(9)?,
                    ),
                ))
            })?
            .collect::<crate::db::Result<Vec<_>>>()?;
        let read = |text: &str| -> Result<Value, TaskError> {
            serde_json::from_str(text).map_err(|e| TaskError::InvalidCommand(e.to_string()))
        };
        rows.into_iter()
            .map(
                |(
                    (id, command, args, read_revision, made_at),
                    (confirmed_seq, edited_at, fields, keep, device_name),
                )| {
                    Ok(PendingChange {
                        client_change_id: id,
                        command,
                        args: read(&args)?,
                        read_revision,
                        made_at,
                        confirmed_seq,
                        edited_at,
                        fields: serde_json::from_value(read(&fields)?)
                            .map_err(|e| TaskError::InvalidCommand(e.to_string()))?,
                        keep_as_overwritten: keep == 1,
                        device_name,
                    })
                },
            )
            .collect()
    }

    /// The Pending Changes not yet answered, in order: what to send.
    pub fn unanswered(&self) -> Result<Vec<PendingChange>, TaskError> {
        Ok(self
            .pending()?
            .into_iter()
            .filter(|change| change.confirmed_seq.is_none())
            .collect())
    }

    /// The bytes of a pending image, to upload.
    pub fn image_bytes(&self, client_change_id: &str) -> Result<Vec<u8>, TaskError> {
        let bytes: Option<Vec<u8>> = self
            .store
            .connect()?
            .query_row(
                "SELECT body FROM copy_pending WHERE client_change_id = ?1",
                params![client_change_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        bytes.ok_or(TaskError::TaskImageNotFound)
    }

    /// The Account's answer to a Pending Change. Applied: the copy keeps it
    /// until the feed brings its entry. Refused: it is taken out and the
    /// others are replayed. An answer to a change the feed already settled
    /// still reports its refusal.
    pub fn answered(&self, outcome: &Outcome) -> Result<Answered, TaskError> {
        let _writing = self.writing();
        let id = &outcome.client_change_id;
        self.store.in_one_command(|| {
            self.store.write(|tx| {
                let last_seq = last_seq_in(tx)?;
                let found: Option<(String, String)> = tx
                    .query_row(
                        "SELECT command, args FROM copy_pending WHERE client_change_id = ?1",
                        params![id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                if outcome.ok {
                    match outcome.seq {
                        Some(seq) if seq > last_seq => {
                            tx.execute(
                                "UPDATE copy_pending SET confirmed_seq = ?2
                                 WHERE client_change_id = ?1",
                                params![id, seq],
                            )?;
                        }
                        // Nothing changed, or the feed already brought it.
                        _ if found.is_some() => {
                            self.rebase(tx, |tx| {
                                tx.execute(
                                    "DELETE FROM copy_pending WHERE client_change_id = ?1",
                                    params![id],
                                )?;
                                Ok(())
                            })?;
                        }
                        _ => {}
                    }
                    return Ok(Answered::Kept);
                }
                if found.is_some() {
                    self.rebase(tx, |tx| {
                        tx.execute(
                            "DELETE FROM copy_pending WHERE client_change_id = ?1",
                            params![id],
                        )?;
                        Ok(())
                    })?;
                }
                let (command, args) = found.unwrap_or_default();
                Ok(Answered::Refused {
                    command,
                    args: serde_json::from_str(&args).unwrap_or(Value::Null),
                    refusal: outcome.error.clone().unwrap_or(Refusal {
                        code: "refused".into(),
                        message: "Tasknotes online refused this change".into(),
                    }),
                })
            })
        })
    }

    /// A change refused before the Account ran it (a full quota, a request
    /// it could not read): taken out like any refusal.
    pub fn refused(&self, client_change_id: &str, refusal: Refusal) -> Result<Answered, TaskError> {
        self.answered(&Outcome {
            client_change_id: client_change_id.to_owned(),
            ok: false,
            error: Some(refusal),
            ..Outcome::default()
        })
    }

    /// Applies the Account's feed entries, which follow the copy's
    /// sequence without a gap, as data, with the Pending Changes replayed on
    /// top. An entry of this device's settles its Pending Change.
    pub fn apply_feed(&self, entries: &[FeedEntry]) -> Result<Applied, TaskError> {
        let _writing = self.writing();
        if entries.is_empty() {
            return Ok(Applied {
                last_seq: self.last_seq()?,
                ..Applied::default()
            });
        }
        let device = format!("{}:", self.device);
        let writer = self.writer();
        self.store.in_one_command(|| {
            self.store.write(|tx| {
                let mut applied = Applied {
                    last_seq: last_seq_in(tx)?,
                    ..Applied::default()
                };
                self.rebase(tx, |tx| {
                    for entry in entries {
                        if entry.seq <= applied.last_seq {
                            continue;
                        }
                        if entry.seq != applied.last_seq + 1 {
                            return Err(TaskError::InvalidFeedPosition);
                        }
                        let own = entry
                            .client_change_id
                            .as_deref()
                            .is_some_and(|id| id.starts_with(&device));
                        if !own {
                            applied.overwritten += overwritten_mine(tx, &entry.rows, &writer)?;
                        }
                        write_rows(tx, &entry.rows)?;
                        keep_pending_image_bytes(tx)?;
                        applied.last_seq = entry.seq;
                        if let Some(id) = &entry.client_change_id {
                            tx.execute(
                                "DELETE FROM copy_pending WHERE client_change_id = ?1",
                                params![id],
                            )?;
                        }
                        if !own {
                            applied.outside = true;
                            for task in created_tasks(&entry.rows) {
                                tx.execute(
                                    "INSERT INTO copy_outside (seq, task_id) VALUES (?1, ?2)",
                                    params![entry.seq, task],
                                )?;
                                applied.created_tasks.push(task);
                            }
                            tx.execute(
                                "UPDATE copy_state SET outside_seq = ?1 WHERE id = 1",
                                params![entry.seq],
                            )?;
                        }
                    }
                    tx.execute(
                        "UPDATE copy_state SET last_seq = ?1 WHERE id = 1",
                        params![applied.last_seq],
                    )?;
                    tx.execute(
                        "DELETE FROM copy_pending WHERE confirmed_seq <= ?1",
                        params![applied.last_seq],
                    )?;
                    Ok(())
                })?;
                Ok(applied)
            })
        })
    }

    /// Whether someone else changed the data after `seen` (a sequence this
    /// answered before), and which Tasks they created: the desktop's
    /// `outside_changes`, for a window on a copy.
    pub fn outside_changes(&self, seen: Option<i64>) -> Result<OutsideChanges, TaskError> {
        let conn = self.store.connect()?;
        let (latest, outside): (i64, i64) = conn.query_row(
            "SELECT last_seq, outside_seq FROM copy_state WHERE id = 1",
            params![],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let Some(seen) = seen else {
            return Ok(OutsideChanges {
                latest,
                ..OutsideChanges::default()
            });
        };
        let changed = outside > seen && outside <= latest;
        let mut created_tasks = Vec::new();
        if changed {
            let mut statement = conn.prepare(
                "SELECT task_id FROM copy_outside WHERE seq > ?1 AND seq <= ?2 ORDER BY seq",
            )?;
            created_tasks = statement
                .query_map(params![seen, latest], |row| row.get(0))?
                .collect::<crate::db::Result<Vec<String>>>()?;
        }
        Ok(OutsideChanges {
            latest,
            changed,
            created_tasks,
        })
    }

    /// Starts building the copy again from the Account (a first sign-in, a
    /// reader too far behind, a Restore): every row goes, and the Pending
    /// Changes wait to be replayed on the new rows and sent (ADR 0021).
    /// After a Restore (`restored`) those not yet applied are kept as
    /// Overwritten Versions instead, and those it applied are gone with
    /// it. Then load the Account's rows with `load_rows` and end with
    /// `finish_rebuild`.
    pub fn begin_rebuild(&self, restored: bool) -> Result<(), TaskError> {
        let _writing = self.writing();
        self.store.write(|tx| {
            with_guards_lifted(tx, |tx| {
                undo(tx)?;
                for (table, _) in FED_TABLES.iter().rev() {
                    clear(tx, table)?;
                }
                tx.execute("DELETE FROM progress_fts", params![])?;
                Ok(())
            })?;
            if restored {
                tx.execute_batch(
                    "DELETE FROM copy_pending WHERE confirmed_seq IS NOT NULL;
                     UPDATE copy_pending SET keep = 1;",
                )?;
            }
            tx.execute_batch(
                "DELETE FROM copy_outside;
                 UPDATE copy_state SET last_seq = 0, outside_seq = 0, loaded = 0 WHERE id = 1;",
            )?;
            Ok(())
        })
    }

    /// One page of the Account's rows, during a rebuild.
    pub fn load_rows(&self, page: &RowsPage) -> Result<(), TaskError> {
        let _writing = self.writing();
        self.store.write(|tx| {
            tx.defer_foreign_keys()?;
            write_rows(tx, &page.rows)
        })
    }

    /// Ends a rebuild: the copy holds the Account at `last_seq`, the
    /// sequence of the first page read. Follow the feed after it.
    pub fn finish_rebuild(&self, last_seq: i64) -> Result<(), TaskError> {
        let _writing = self.writing();
        self.store.in_one_command(|| {
            self.store.write(|tx| {
                tx.execute(
                    "UPDATE copy_state SET last_seq = ?1, loaded = 1 WHERE id = 1",
                    params![last_seq],
                )?;
                // Applied before the rows were read: already in them.
                tx.execute(
                    "DELETE FROM copy_pending WHERE confirmed_seq <= ?1",
                    params![last_seq],
                )?;
                self.rebase(tx, |_| Ok(()))
            })
        })
    }

    /// Keeps the bytes of an image the copy has only described, once they
    /// prove to be exactly its own.
    pub fn keep_image_bytes(&self, id: &str, bytes: &[u8]) -> Result<TaskImage, TaskError> {
        let _writing = self.writing();
        let image = self.store.task_image(id)?;
        if !image.holds(bytes) {
            return Err(TaskError::InvalidTaskImage);
        }
        self.store.write(|tx| {
            tx.execute(
                "UPDATE task_images SET bytes = ?2 WHERE id = ?1 AND bytes IS NULL",
                params![id, bytes.to_vec()],
            )?;
            Ok(())
        })?;
        Ok(image)
    }

    /// Takes every Pending Change out, runs `between` on the Account's own
    /// data, then replays the Pending Changes that remain, in order.
    fn rebase(
        &self,
        tx: &Transaction,
        between: impl FnOnce(&Transaction) -> Result<(), TaskError>,
    ) -> Result<(), TaskError> {
        tx.defer_foreign_keys()?;
        undo(tx)?;
        between(tx)?;
        let mut statement = tx.prepare(
            "SELECT p.client_change_id, p.command, p.args, p.body, p.read_revision,
                    coalesce(p.edited_at, p.made_at), p.fields, p.keep, s.device_name
             FROM copy_pending AS p, copy_state AS s ORDER BY p.n",
        )?;
        let waiting = statement
            .query_map(params![], |row| {
                Ok((
                    (
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<Vec<u8>>>(3)?,
                    ),
                    (
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, Option<String>>(8)?,
                    ),
                ))
            })?
            .collect::<crate::db::Result<Vec<_>>>()?;
        drop(statement);
        let writer = self.writer();
        for ((id, command, args, body), (read_revision, edited_at, fields, keep, name)) in waiting {
            let args: Value = serde_json::from_str(&args)
                .map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
            let edit = DeviceEdit {
                edited_at,
                read_revision,
                fields: serde_json::from_str(&fields)
                    .map_err(|e| TaskError::InvalidCommand(e.to_string()))?,
                keep: keep == 1,
                writer: writer.clone(),
                writer_name: name.unwrap_or_else(|| "Mac".into()),
            };
            // A change the copy now refuses waits, showing nothing, for the
            // Account's own answer.
            let _ = self.run_pending(tx, &id, &command, &args, body, Some(&edit))?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageArgs {
    id: String,
    task_id: String,
    media_type: String,
}

/// The copy's own tables.
const COPY_TABLES: &str = "
    CREATE TABLE IF NOT EXISTS copy_state (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        device TEXT NOT NULL,
        account TEXT NOT NULL,
        last_seq INTEGER NOT NULL DEFAULT 0,
        outside_seq INTEGER NOT NULL DEFAULT 0,
        loaded INTEGER NOT NULL DEFAULT 0,
        capturing INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS copy_pending (
        n INTEGER PRIMARY KEY AUTOINCREMENT,
        client_change_id TEXT NOT NULL UNIQUE,
        command TEXT NOT NULL,
        args TEXT NOT NULL,
        body BLOB,
        read_revision INTEGER NOT NULL,
        made_at INTEGER NOT NULL,
        confirmed_seq INTEGER
    );
    CREATE TABLE IF NOT EXISTS copy_before (
        n INTEGER PRIMARY KEY AUTOINCREMENT,
        tbl TEXT NOT NULL,
        key TEXT NOT NULL,
        row TEXT,
        UNIQUE (tbl, key)
    );
    CREATE TABLE IF NOT EXISTS copy_outside (
        seq INTEGER NOT NULL,
        task_id TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS copy_step (
        n INTEGER PRIMARY KEY AUTOINCREMENT,
        tbl TEXT NOT NULL,
        key TEXT NOT NULL,
        row TEXT,
        UNIQUE (tbl, key)
    );
";

/// Adds a column a copy made by an older version lacks.
fn add_column(tx: &Transaction, table: &str, column: &str, sql: &str) -> Result<(), TaskError> {
    let found: i64 = tx.query_row(
        "SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2",
        params![table, column],
        |row| row.get(0),
    )?;
    if found == 0 {
        tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {sql};"))?;
    }
    Ok(())
}

fn state_in(tx: &Transaction, column: &str) -> Result<i64, TaskError> {
    Ok(tx.query_row(
        &format!("SELECT {column} FROM copy_state WHERE id = 1"),
        params![],
        |row| row.get(0),
    )?)
}

/// The fields the change just run changed, from the rows it noted in
/// `copy_step` as they were before it.
fn step_fields(tx: &Transaction) -> Result<Vec<FieldEdit>, TaskError> {
    let mut statement = tx.prepare("SELECT tbl, key, row FROM copy_step ORDER BY n")?;
    let noted = statement
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<crate::db::Result<Vec<_>>>()?;
    drop(statement);
    let read = |text: &str| -> Result<Value, TaskError> {
        serde_json::from_str(text).map_err(|e| TaskError::InvalidCommand(e.to_string()))
    };
    let mut fields = Vec::new();
    for (table, key, before) in noted {
        let key = read(&key)?;
        let before = before.as_deref().map(read).transpose()?;
        let Some((_, columns)) = FED_TABLES.iter().find(|(name, _)| *name == table) else {
            continue;
        };
        let select = crate::commands::row_select(tx, &table, columns)?;
        let after: Option<String> = tx
            .query_row(&select, params![key.to_string()], |row| row.get(0))
            .optional()?;
        let after = after.as_deref().map(read).transpose()?;
        fields.extend(crate::overwritten::changed_fields(
            &table,
            &key,
            before.as_ref(),
            after.as_ref(),
        ));
    }
    tx.execute("DELETE FROM copy_step", params![])?;
    Ok(fields)
}

/// How many Overwritten Versions in `rows` are new and hold an edit of
/// this device's.
fn overwritten_mine(tx: &Transaction, rows: &[FeedRow], writer: &str) -> Result<usize, TaskError> {
    let mut mine = 0;
    for row in rows.iter().filter(|r| r.table == "overwritten_versions") {
        let Some(values) = &row.row else { continue };
        if values["writer"] != writer || !values["dismissed_at"].is_null() {
            continue;
        }
        let known: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM overwritten_versions WHERE id = ?1",
                params![values["id"].as_str()],
                |row| row.get(0),
            )
            .optional()?;
        if known.is_none() {
            mine += 1;
        }
    }
    Ok(mine)
}

fn last_seq_in(tx: &Transaction) -> Result<i64, TaskError> {
    Ok(tx.query_row(
        "SELECT last_seq FROM copy_state WHERE id = 1",
        params![],
        |row| row.get(0),
    )?)
}

/// The triggers that note, while a Pending Change runs, each row of
/// `table` as it was before the change first touched it: `NULL` for a row
/// that did not exist. A row first noted keeps its note.
fn before_triggers(tx: &Transaction, table: &str, key: &[&str]) -> Result<String, TaskError> {
    let columns = crate::commands::row_columns(tx, table)?;
    let object = |row: &str| {
        let pairs: Vec<String> = columns
            .iter()
            .map(|c| format!("'{c}', {row}.\"{c}\""))
            .collect();
        format!("json_object({})", pairs.join(", "))
    };
    let key_of = |row: &str| {
        let parts: Vec<String> = key.iter().map(|c| format!("{row}.\"{c}\"")).collect();
        format!("json_array({})", parts.join(", "))
    };
    let existing = |row: &str| {
        let matches: Vec<String> = key
            .iter()
            .map(|c| format!("t.\"{c}\" = {row}.\"{c}\""))
            .collect();
        format!(
            "(SELECT {} FROM \"{table}\" AS t WHERE {})",
            object("t"),
            matches.join(" AND ")
        )
    };
    let when = "WHEN (SELECT capturing FROM copy_state WHERE id = 1)";
    let note = "INSERT OR IGNORE INTO copy_before (tbl, key, row) VALUES";
    // The same rows as this one change first found them (`copy_step`).
    let step = "INSERT OR IGNORE INTO copy_step (tbl, key, row) VALUES";
    let (new, old, old_row, existing_new) =
        (key_of("NEW"), key_of("OLD"), object("OLD"), existing("NEW"));
    Ok(format!(
        "CREATE TRIGGER copy_{table}_insert AFTER INSERT ON \"{table}\" {when}
         BEGIN {note} ('{table}', {new}, NULL); {step} ('{table}', {new}, NULL); END;
         CREATE TRIGGER copy_{table}_update BEFORE UPDATE ON \"{table}\" {when}
         BEGIN {note} ('{table}', {old}, {old_row}), ('{table}', {new}, {existing_new});
               {step} ('{table}', {old}, {old_row}), ('{table}', {new}, {existing_new}); END;
         CREATE TRIGGER copy_{table}_delete BEFORE DELETE ON \"{table}\" {when}
         BEGIN {note} ('{table}', {old}, {old_row}); {step} ('{table}', {old}, {old_row}); END;"
    ))
}

/// Puts back every row a Pending Change touched, as the Account had it.
fn undo(tx: &Transaction) -> Result<(), TaskError> {
    let mut statement = tx.prepare("SELECT tbl, key, row FROM copy_before ORDER BY n")?;
    let noted = statement
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<crate::db::Result<Vec<_>>>()?;
    drop(statement);
    if noted.is_empty() {
        return Ok(());
    }
    let mut rows = Vec::with_capacity(noted.len());
    for (table, key, row) in noted {
        rows.push(FeedRow {
            table,
            key: serde_json::from_str(&key)
                .map_err(|e| TaskError::InvalidCommand(e.to_string()))?,
            row: row
                .map(|text| serde_json::from_str(&text))
                .transpose()
                .map_err(|e| TaskError::InvalidCommand(e.to_string()))?,
        });
    }
    // Parents first, as the feed lists them.
    rows.sort_by_key(|row| table_rank(&row.table));
    write_rows(tx, &rows)?;
    tx.execute("DELETE FROM copy_before", params![])?;
    Ok(())
}

fn table_rank(table: &str) -> usize {
    FED_TABLES
        .iter()
        .position(|(name, _)| *name == table)
        .unwrap_or(usize::MAX)
}

/// Writes `rows` as they are, without any rule: present rows in order
/// (parents first), then the rows that are gone, children first.
fn write_rows(tx: &Transaction, rows: &[FeedRow]) -> Result<(), TaskError> {
    if rows.is_empty() {
        return Ok(());
    }
    with_guards_lifted(tx, |tx| {
        for row in rows {
            if let Some(values) = &row.row {
                upsert(tx, &row.table, values)?;
            }
        }
        let gone: Vec<&FeedRow> = rows.iter().filter(|row| row.row.is_none()).collect();
        let mut left: Vec<&FeedRow> = gone.into_iter().rev().collect();
        // A List or Folder whose child is still there refuses at once
        // (`ON DELETE RESTRICT`): try again until each has gone.
        while !left.is_empty() {
            let before = left.len();
            let mut again = Vec::new();
            for row in left {
                match delete(tx, row) {
                    Ok(()) => {}
                    Err(TaskError::Sqlite(_))
                        if matches!(row.table.as_str(), "lists" | "note_folders") =>
                    {
                        again.push(row)
                    }
                    Err(error) => return Err(error),
                }
            }
            if again.len() == before {
                return Err(TaskError::InvalidFeedPosition);
            }
            left = again;
        }
        Ok(())
    })
}

fn key_columns(table: &str) -> Result<&'static [&'static str], TaskError> {
    FED_TABLES
        .iter()
        .find(|(name, _)| *name == table)
        .map(|(_, key)| *key)
        .ok_or_else(|| TaskError::InvalidCommand(format!("Unknown table {table:?}")))
}

/// Writes one row as the Account has it: updated in place, so no `ON
/// DELETE` action touches its children, or added.
fn upsert(tx: &Transaction, table: &str, values: &Value) -> Result<(), TaskError> {
    let key = key_columns(table)?;
    let columns = crate::commands::row_columns(tx, table)?;
    let object = values
        .as_object()
        .ok_or_else(|| TaskError::InvalidCommand(format!("A row of {table} is not an object")))?;
    let json = values.to_string();
    let get = |c: &str| format!("json_extract(?1, '$.\"{c}\"')");
    let present: Vec<&String> = columns.iter().filter(|c| object.contains_key(*c)).collect();
    let sets: Vec<String> = present
        .iter()
        .filter(|c| !key.contains(&c.as_str()))
        .map(|c| format!("\"{c}\" = {}", get(c)))
        .collect();
    let matches: Vec<String> = key
        .iter()
        .map(|c| format!("\"{c}\" = {}", get(c)))
        .collect();
    let changed = if sets.is_empty() {
        tx.query_row(
            &format!(
                "SELECT count(*) FROM \"{table}\" WHERE {}",
                matches.join(" AND ")
            ),
            params![json],
            |row| row.get::<_, i64>(0),
        )? as usize
    } else {
        tx.execute(
            &format!(
                "UPDATE \"{table}\" SET {} WHERE {}",
                sets.join(", "),
                matches.join(" AND ")
            ),
            params![json],
        )?
    };
    if changed == 0 {
        let names: Vec<String> = present.iter().map(|c| format!("\"{c}\"")).collect();
        let selects: Vec<String> = present.iter().map(|c| get(c)).collect();
        tx.execute(
            &format!(
                "INSERT INTO \"{table}\" ({}) VALUES ({})",
                names.join(", "),
                selects.join(", ")
            ),
            params![json],
        )?;
    }
    Ok(())
}

fn delete(tx: &Transaction, row: &FeedRow) -> Result<(), TaskError> {
    let key = key_columns(&row.table)?;
    let matches: Vec<String> = key
        .iter()
        .enumerate()
        .map(|(i, c)| format!("\"{c}\" = json_extract(?1, '$[{i}]')"))
        .collect();
    let json = row.key.to_string();
    // Progress Entries are never deleted, so their search index has no
    // delete trigger: an entry the copy only guessed goes from it here.
    if row.table == "progress_entries" {
        tx.execute(
            "DELETE FROM progress_fts WHERE rowid = json_extract(?1, '$[0]')",
            params![json],
        )?;
    }
    tx.execute(
        &format!(
            "DELETE FROM \"{}\" WHERE {}",
            row.table,
            matches.join(" AND ")
        ),
        params![json],
    )?;
    Ok(())
}

fn clear(tx: &Transaction, table: &str) -> Result<(), TaskError> {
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
        tx.execute(&format!("DELETE FROM \"{table}\""), params![])?;
    }
    Ok(())
}

/// Runs `body` with the append-only guards of Audit Entries and Pomodoro
/// sessions lifted: only rows the copy guessed, or the Account's own rows,
/// are ever written under them.
fn with_guards_lifted(
    tx: &Transaction,
    body: impl FnOnce(&Transaction) -> Result<(), TaskError>,
) -> Result<(), TaskError> {
    let guards = crate::snapshot::append_only_triggers(tx)?;
    for (name, _) in &guards {
        tx.execute_batch(&format!("DROP TRIGGER {name};"))?;
    }
    body(tx)?;
    for (_, sql) in &guards {
        tx.execute_batch(sql)?;
    }
    Ok(())
}

/// An image of this device's arrives from the Account described only: its
/// bytes are still in the Pending Change that uploaded them.
fn keep_pending_image_bytes(tx: &Transaction) -> Result<(), TaskError> {
    tx.execute(
        &format!(
            "UPDATE task_images SET bytes = (
                 SELECT body FROM copy_pending
                 WHERE command = '{IMAGE_COMMAND}' AND json_extract(args, '$.id') = task_images.id)
             WHERE bytes IS NULL AND id IN (
                 SELECT json_extract(args, '$.id') FROM copy_pending
                 WHERE command = '{IMAGE_COMMAND}')"
        ),
        params![],
    )?;
    Ok(())
}

/// The Tasks an entry's applied Audit Entries say were created.
fn created_tasks(rows: &[FeedRow]) -> Vec<String> {
    rows.iter()
        .filter(|row| row.table == "audit_entries")
        .filter_map(|row| row.row.as_ref())
        .filter(|row| {
            row["action"] == AuditAction::TaskCreate.as_str()
                && row["outcome"] == AuditOutcome::Applied.as_str()
        })
        .filter_map(|row| row["entity_id"].as_str().map(str::to_owned))
        .collect()
}
