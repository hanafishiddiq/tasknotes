//! The Account's own settings, one row per database (schema v31). For now
//! its IANA time zone (ADR 0015), which decides calendar days in the core:
//! the daily Snapshot and Pomodoro "today". The row is fed like any data
//! row, so every Device Copy reads the same days.

use serde::{Deserialize, Serialize};

use crate::calendar::TimeZone;
use crate::db::{Transaction, params};
use crate::tasks::{TaskError, TaskStore, current_millis};

/// What the Account keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSettings {
    /// An IANA name, such as `Asia/Jakarta`.
    pub time_zone: String,
    pub revision: i64,
    pub updated_at: i64,
}

/// Sets the time zone, from the revision the device last read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTimeZone {
    pub time_zone: String,
    pub expected_revision: i64,
}

/// v31: the settings row. A file starts in the Mac's own zone, so its days
/// stay where they were; a Durable Object starts in UTC until the device
/// that signs in gives its zone (Ticket 02).
pub(crate) fn migrate_v31(migration: &Transaction) -> Result<(), TaskError> {
    #[cfg(not(target_arch = "wasm32"))]
    let zone = TimeZone::system_name().unwrap_or_else(|| "UTC".to_owned());
    #[cfg(target_arch = "wasm32")]
    let zone = "UTC".to_owned();
    migration.execute_batch(
        "CREATE TABLE account_settings (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             time_zone TEXT NOT NULL CHECK (length(time_zone) BETWEEN 1 AND 64),
             revision INTEGER NOT NULL CHECK (revision >= 1),
             updated_at INTEGER NOT NULL
         )",
    )?;
    migration.execute(
        "INSERT INTO account_settings (id, time_zone, revision, updated_at)
         VALUES (1, ?1, 1, ?2)",
        params![zone, current_millis()?],
    )?;
    crate::commands::add_capture_triggers(migration, "account_settings")?;
    migration.execute("UPDATE schema_meta SET version = 31", ())?;
    crate::db::set_schema_version(migration, 31)?;
    Ok(())
}

fn read(conn: &crate::db::Connection) -> Result<AccountSettings, TaskError> {
    Ok(conn.query_row(
        "SELECT time_zone, revision, updated_at FROM account_settings WHERE id = 1",
        params![],
        |row| {
            Ok(AccountSettings {
                time_zone: row.get(0)?,
                revision: row.get(1)?,
                updated_at: row.get(2)?,
            })
        },
    )?)
}

impl TaskStore {
    /// The Account's settings. Every interface may read them.
    pub fn account_settings(&self) -> Result<AccountSettings, TaskError> {
        read(&*self.connect()?)
    }

    /// The wall clock of the Account's calendar days.
    pub fn time_zone(&self) -> Result<TimeZone, TaskError> {
        let name = self.account_settings()?.time_zone;
        TimeZone::named(&name).ok_or(TaskError::StoredTimeZoneUnknown(name))
    }

    /// Sets the Account's time zone: the person's own device does, from
    /// its own zone. Neither the CLI nor an AI agent may.
    pub fn set_time_zone(&self, input: SetTimeZone) -> Result<AccountSettings, TaskError> {
        self.require_desktop()?;
        let zone = TimeZone::named(&input.time_zone).ok_or(TaskError::InvalidTimeZone)?;
        let now = current_millis()?;
        self.write(|tx| {
            let changed = tx.execute(
                "UPDATE account_settings
                 SET time_zone = ?1, revision = revision + 1, updated_at = ?2
                 WHERE id = 1 AND revision = ?3",
                params![zone.name(), now, input.expected_revision],
            )?;
            if changed == 0 {
                return Err(TaskError::SettingsRevisionConflict);
            }
            read(tx)
        })
    }

    /// The desktop app gives the Account this computer's zone when it
    /// differs (the person travelled), so its days follow the Mac as they
    /// did before the zone was stored. `None` when nothing changed.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn follow_this_computers_time_zone(&self) -> Result<Option<AccountSettings>, TaskError> {
        let Some(name) = TimeZone::system_name() else {
            return Ok(None);
        };
        let settings = self.account_settings()?;
        if settings.time_zone == name {
            return Ok(None);
        }
        self.set_time_zone(SetTimeZone {
            time_zone: name,
            expected_revision: settings.revision,
        })
        .map(Some)
    }
}
