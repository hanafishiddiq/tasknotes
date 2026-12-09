//! The native backend: rusqlite. Used by the desktop's Device Copy, the CLI,
//! MCP, the tests and the one-time move into an Account (ADR 0015).

use std::ops::Deref;
use std::path::Path;
use std::time::Duration;

use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;

use super::{
    Error, ErrorCode, MAX_COMPOUND_SELECT, MAX_LIKE_PATTERN_BYTES, MAX_PARAMETERS, Outcome, Result,
    TransactionBehavior, Value,
};

/// A database file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    path: std::path::PathBuf,
}

impl Database {
    pub fn at(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// One open database file.
#[repr(transparent)]
pub struct Connection {
    raw: rusqlite::Connection,
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::QueryReturnedNoRows => Error::QueryReturnedNoRows,
            rusqlite::Error::SqliteFailure(failure, message) => {
                let code = match failure.code {
                    rusqlite::ErrorCode::ConstraintViolation => ErrorCode::Constraint,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                        ErrorCode::Busy
                    }
                    _ => ErrorCode::Other,
                };
                Error::Sqlite {
                    code,
                    message: message.unwrap_or_else(|| failure.to_string()),
                }
            }
            other => Error::Sqlite {
                code: ErrorCode::Other,
                message: other.to_string(),
            },
        }
    }
}

impl From<rusqlite::Error> for crate::tasks::TaskError {
    fn from(error: rusqlite::Error) -> Self {
        crate::tasks::TaskError::Sqlite(error.into())
    }
}

fn to_rusqlite(value: &Value) -> rusqlite::types::Value {
    match value {
        Value::Null => rusqlite::types::Value::Null,
        Value::Integer(i) => rusqlite::types::Value::Integer(*i),
        Value::Real(f) => rusqlite::types::Value::Real(*f),
        Value::Text(s) => rusqlite::types::Value::Text(s.clone()),
        Value::Blob(b) => rusqlite::types::Value::Blob(b.clone()),
    }
}

fn from_rusqlite(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Integer(i),
        ValueRef::Real(f) => Value::Real(f),
        ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::Blob(b.to_vec()),
    }
}

impl Connection {
    fn wrap(raw: rusqlite::Connection) -> Result<Self> {
        // The Durable Object's limits, so the native suite catches any
        // statement that would be refused online.
        raw.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, MAX_PARAMETERS as i32)?;
        raw.set_limit(
            Limit::SQLITE_LIMIT_COMPOUND_SELECT,
            MAX_COMPOUND_SELECT as i32,
        )?;
        raw.set_limit(
            Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH,
            MAX_LIKE_PATTERN_BYTES as i32,
        )?;
        raw.set_prepared_statement_cache_capacity(64);
        Ok(Self { raw })
    }

    pub fn open(path: &Path) -> Result<Self> {
        Self::wrap(rusqlite::Connection::open(path)?)
    }

    pub fn open_read_only(path: &Path) -> Result<Self> {
        Self::wrap(rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?)
    }

    pub fn open_read_write(path: &Path) -> Result<Self> {
        Self::wrap(rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::wrap(rusqlite::Connection::open_in_memory()?)
    }

    /// Replaces this database with a copy of `source` in one backup step,
    /// which holds the write lock on this file for the whole copy: other
    /// connections see the old data or the new, never a mix. `false` when
    /// the lock stayed taken for longer than `give_up_after`.
    pub fn copy_from(&mut self, source: &Connection, give_up_after: Duration) -> Result<bool> {
        use rusqlite::backup::{Backup, StepResult};
        let copy = Backup::new(&source.raw, &mut self.raw)?;
        let started = std::time::Instant::now();
        loop {
            match copy.step(-1)? {
                StepResult::Done => return Ok(true),
                StepResult::More => {}
                _ if started.elapsed() >= give_up_after => return Ok(false),
                _ => std::thread::sleep(Duration::from_millis(25)),
            }
        }
    }

    pub fn busy_timeout(&self, timeout: Duration) -> Result<()> {
        Ok(self.raw.busy_timeout(timeout)?)
    }

    pub fn enable_foreign_keys(&self) -> Result<()> {
        Ok(self.raw.pragma_update(None, "foreign_keys", true)?)
    }

    pub fn use_wal(&self) -> Result<()> {
        Ok(self.raw.pragma_update(None, "journal_mode", "WAL")?)
    }

    pub fn use_rollback_journal(&self) -> Result<()> {
        Ok(self
            .raw
            .pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()))?)
    }

    pub fn set_query_only(&self, on: bool) -> Result<()> {
        Ok(self.raw.pragma_update(None, "query_only", on)?)
    }

    pub fn query_only(&self) -> Result<bool> {
        Ok(self
            .raw
            .pragma_query_value(None, "query_only", |r| r.get(0))?)
    }

    /// Foreign keys are checked when the transaction commits, not per
    /// statement. Only inside a transaction.
    pub fn defer_foreign_keys(&self) -> Result<()> {
        Ok(self.raw.pragma_update(None, "defer_foreign_keys", true)?)
    }

    pub(crate) fn legacy_user_version(&self) -> Result<i64> {
        Ok(self
            .raw
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    /// Kept beside `schema_meta` on files, so an older Tasknotes that only
    /// reads `user_version` still refuses a newer database.
    pub(crate) fn set_legacy_user_version(&self, version: i64) -> Result<()> {
        Ok(self.raw.pragma_update(None, "user_version", version)?)
    }

    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        Ok(self.raw.execute_batch(sql)?)
    }

    pub(super) fn run(&self, sql: &str, values: Vec<Value>) -> Result<Outcome> {
        let mut stmt = self.raw.prepare_cached(sql)?;
        let expected = stmt.parameter_count();
        if expected != values.len() {
            return Err(Error::InvalidParameterCount {
                expected,
                given: values.len(),
            });
        }
        for (i, value) in values.iter().enumerate() {
            stmt.raw_bind_parameter(i + 1, to_rusqlite(value))?;
        }
        let columns = stmt.column_count();
        if columns == 0 {
            let changes = stmt.raw_execute()?;
            return Ok(Outcome {
                rows: Vec::new(),
                changes,
            });
        }
        let mut out = Vec::new();
        let mut rows = stmt.raw_query();
        while let Some(row) = rows.next()? {
            let mut values = Vec::with_capacity(columns);
            for c in 0..columns {
                values.push(from_rusqlite(row.get_ref(c)?));
            }
            out.push(values);
        }
        drop(rows);
        Ok(Outcome {
            rows: out,
            changes: self.raw.changes() as usize,
        })
    }

    pub fn transaction(&mut self) -> Result<Transaction<'_>> {
        Ok(Transaction {
            raw: self.raw.transaction()?,
        })
    }

    pub fn transaction_with_behavior(
        &mut self,
        behavior: TransactionBehavior,
    ) -> Result<Transaction<'_>> {
        let behavior = match behavior {
            TransactionBehavior::Deferred => rusqlite::TransactionBehavior::Deferred,
            TransactionBehavior::Immediate => rusqlite::TransactionBehavior::Immediate,
            TransactionBehavior::Exclusive => rusqlite::TransactionBehavior::Exclusive,
        };
        Ok(Transaction {
            raw: self.raw.transaction_with_behavior(behavior)?,
        })
    }

    /// Runs `f` as one unit. On a file each write transaction inside already
    /// is one; the boundary only matters on a Durable Object.
    pub fn boundary<T, E: From<Error>>(&self, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        f()
    }
}

/// A write or read transaction: commit it, or dropping it rolls it back.
pub struct Transaction<'conn> {
    raw: rusqlite::Transaction<'conn>,
}

impl Transaction<'_> {
    pub fn commit(self) -> Result<()> {
        super::check_deferred_foreign_keys(&self)?;
        Ok(self.raw.commit()?)
    }

    pub fn rollback(self) -> Result<()> {
        Ok(self.raw.rollback()?)
    }
}

impl Deref for Transaction<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        let raw: &rusqlite::Connection = &self.raw;
        // SAFETY: `Connection` is `repr(transparent)` over `rusqlite::Connection`.
        unsafe { &*(raw as *const rusqlite::Connection as *const Connection) }
    }
}
