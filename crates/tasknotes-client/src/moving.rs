//! The one-time move of the data from before Accounts (ADR 0020).
//!
//! [`prepare`] reads the old database without ever opening it for writing:
//! it copies it whole into a Backup that is kept on this Mac and never
//! pruned, upgrades a second copy to the latest schema, and turns that copy
//! into a Snapshot. [`send`] loads the Snapshot into an Account that holds
//! nothing yet, gives it the images' bytes, then takes a Manual Snapshot of
//! the Account and counts its rows: every table travels unchanged, nothing
//! is replayed, and the counts before and after must match. An Account that
//! already holds something refuses it, so a second move cannot happen; a
//! move cut off after its rows arrived is finished by trying again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use tasknotes_core::snapshot::Snapshot;
use tasknotes_core::tasks::TaskStore;

use crate::online::Online;
use crate::remote::RemoteError;

/// The folder, next to the old database, that keeps the move's Backup and
/// its record.
pub const KEPT_DIR: &str = "before-account";
/// The record of a finished move.
const MOVED_FILE: &str = "moved.json";
/// How the images line is named in the counts.
pub const IMAGES: &str = "images";

/// Rows per table, and the images as [`IMAGES`].
pub type Counts = BTreeMap<String, u64>;

#[derive(Debug)]
pub enum MoveError {
    /// There is no database from before Accounts.
    NothingToMove,
    /// The Account already holds something.
    AccountNotEmpty,
    Local(String),
    Online(RemoteError),
    /// The Account's rows do not match what was sent.
    Mismatch(Report),
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NothingToMove => f.write_str("There is no data from before Accounts on this Mac"),
            Self::AccountNotEmpty => f.write_str(
                "This Account already holds data, so the data on this Mac cannot be moved into it",
            ),
            Self::Local(why) => write!(f, "The data on this Mac could not be read: {why}"),
            Self::Online(error) => error.fmt(f),
            Self::Mismatch(_) => f.write_str(
                "The Account's rows do not match the data sent; the data on this Mac is unchanged",
            ),
        }
    }
}

impl From<tasknotes_core::tasks::TaskError> for MoveError {
    fn from(error: tasknotes_core::tasks::TaskError) -> Self {
        Self::Local(error.to_string())
    }
}

impl From<rusqlite::Error> for MoveError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Local(error.to_string())
    }
}

impl From<std::io::Error> for MoveError {
    fn from(error: std::io::Error) -> Self {
        Self::Local(error.to_string())
    }
}

impl From<RemoteError> for MoveError {
    fn from(error: RemoteError) -> Self {
        match error {
            RemoteError::Refused(refusal) if refusal.code == "account_not_empty" => {
                Self::AccountNotEmpty
            }
            other => Self::Online(other),
        }
    }
}

/// What a move counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub before: Counts,
    pub after: Counts,
    /// The Backup of the old database, kept on this Mac.
    pub backup: PathBuf,
}

impl Report {
    pub fn matches(&self) -> bool {
        self.before == self.after
    }
}

/// A finished move, as recorded beside its Backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub account_id: String,
    pub moved_at: i64,
    pub report: Report,
}

/// The old data, read and ready to send.
pub struct Prepared {
    pub backup: PathBuf,
    pub snapshot: Snapshot,
    pub before: Counts,
    work: PathBuf,
    store: TaskStore,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

/// Where the Account receives the move.
pub trait Target {
    fn import(&self, snapshot: &Snapshot) -> Result<Vec<String>, RemoteError>;
    fn put_image(&self, id: &str, media_type: &str, bytes: &[u8]) -> Result<(), RemoteError>;
    /// A Snapshot of the Account as it is now.
    fn snapshot_now(&self) -> Result<Snapshot, RemoteError>;
}

impl Target for Online {
    fn import(&self, snapshot: &Snapshot) -> Result<Vec<String>, RemoteError> {
        Online::import(self, snapshot)
    }

    fn put_image(&self, id: &str, media_type: &str, bytes: &[u8]) -> Result<(), RemoteError> {
        Online::put_image(self, id, media_type, bytes)
    }

    fn snapshot_now(&self) -> Result<Snapshot, RemoteError> {
        let entry = self.take_snapshot()?;
        self.snapshot(&entry.id)
    }
}

/// The folder that keeps the move's Backup, beside `old`.
pub fn kept_dir(old: &Path) -> PathBuf {
    old.parent().unwrap_or(Path::new(".")).join(KEPT_DIR)
}

/// The finished move recorded beside `old`, if there is one.
pub fn moved(old: &Path) -> Option<Moved> {
    let text = std::fs::read(kept_dir(old).join(MOVED_FILE)).ok()?;
    serde_json::from_slice(&text).ok()
}

/// Reads the old database at `old` (never for writing), keeps a Backup of it
/// and makes the Snapshot to send.
pub fn prepare(old: &Path, now_ms: i64) -> Result<Prepared, MoveError> {
    if !old.is_file() {
        return Err(MoveError::NothingToMove);
    }
    let kept = kept_dir(old);
    std::fs::create_dir_all(&kept)?;
    let backup = kept.join(format!("tasknotes-{now_ms}.db"));
    let source = Connection::open_with_flags(
        old,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    source.busy_timeout(std::time::Duration::from_secs(5))?;
    source.backup(
        rusqlite::MAIN_DB,
        &backup,
        None::<fn(rusqlite::backup::Progress)>,
    )?;
    drop(source);

    let work = kept.join(format!(".moving-{now_ms}"));
    std::fs::create_dir_all(&work)?;
    let copy = work.join("tasknotes.db");
    std::fs::copy(&backup, &copy)?;
    let store = TaskStore::open(&copy)?;
    let snapshot = store.take_snapshot()?;
    let before = counts(&snapshot);
    Ok(Prepared {
        backup,
        snapshot,
        before,
        work,
        store,
    })
}

/// Sends the prepared data into the Account `account_id`, then counts what
/// the Account holds. A move whose counts match is recorded.
pub fn send(
    prepared: &Prepared,
    target: &dyn Target,
    account_id: &str,
    now_ms: i64,
) -> Result<Report, MoveError> {
    let kept = prepared.backup.parent().unwrap_or(Path::new("."));
    let images = match target.import(&prepared.snapshot) {
        Ok(images) => images,
        // An earlier attempt got the rows in and stopped before its images
        // or its count (the network dropped): when nothing was recorded and
        // the Account holds exactly this Mac's rows, the move goes on from
        // there, sending the images again. A finished move stays refused.
        Err(error) => match MoveError::from(error) {
            MoveError::AccountNotEmpty
                if !kept.join(MOVED_FILE).exists()
                    && counts(&target.snapshot_now()?) == prepared.before =>
            {
                prepared
                    .snapshot
                    .images
                    .iter()
                    .map(|i| i.id.clone())
                    .collect()
            }
            other => return Err(other),
        },
    };
    for id in images {
        let (image, bytes) = prepared.store.read_task_image(&id)?;
        target.put_image(&image.id, &image.media_type, &bytes)?;
    }
    let report = Report {
        before: prepared.before.clone(),
        after: counts(&target.snapshot_now()?),
        backup: prepared.backup.clone(),
    };
    if !report.matches() {
        return Err(MoveError::Mismatch(report));
    }
    let record = Moved {
        account_id: account_id.to_owned(),
        moved_at: now_ms,
        report: report.clone(),
    };
    let text = serde_json::to_vec_pretty(&record).map_err(|e| MoveError::Local(e.to_string()))?;
    std::fs::write(kept.join(MOVED_FILE), text)?;
    Ok(report)
}

/// Rows per table of `snapshot`, and its images.
pub fn counts(snapshot: &Snapshot) -> Counts {
    let mut counts: Counts = snapshot
        .tables
        .iter()
        .map(|table| (table.name.clone(), table.rows.len() as u64))
        .collect();
    counts.insert(IMAGES.into(), snapshot.images.len() as u64);
    counts
}
