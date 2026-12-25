//! The native backend: rusqlite. Used by the desktop's Device Copy, the CLI,
//! MCP, the tests and the one-time move into an Account (ADR 0015), and by
//! the website's Device Copy (ADR 0016), where each database has one
//! connection that every operation shares: the browser's file system takes
//! one at a time, and a Web Worker runs one operation at a time anyway.

use std::cell::RefCell;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(browser))]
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

thread_local! {
    /// The connection each pinned database shares on this thread (`pin`).
    static PINNED: RefCell<Vec<(PathBuf, Rc<Connection>)>> = const { RefCell::new(Vec::new()) };
}

impl Database {
    /// Runs `f` with every connection to this database on this thread being
    /// `conn`, so a command's own transaction holds the core's writes inside
    /// it as savepoints, as nested `transactionSync` calls do on a Durable
    /// Object. Unpinned again when `f` returns or panics.
    pub fn pin<T>(&self, conn: Connection, f: impl FnOnce() -> T) -> T {
        struct Unpin;
        impl Drop for Unpin {
            fn drop(&mut self) {
                PINNED.with(|pinned| pinned.borrow_mut().pop());
            }
        }
        PINNED.with(|pinned| pinned.borrow_mut().push((self.path.clone(), Rc::new(conn))));
        let _unpin = Unpin;
        f()
    }

    /// The connection this database is pinned to on this thread, if any.
    pub fn pinned(&self) -> Option<Conn> {
        PINNED.with(|pinned| {
            pinned
                .borrow()
                .iter()
                .rev()
                .find(|(path, _)| *path == self.path)
                .map(|(_, conn)| Conn::Shared(Rc::clone(conn)))
        })
    }
}

#[cfg(browser)]
thread_local! {
    /// The one connection to each open database.
    static SHARED: RefCell<Vec<(PathBuf, Rc<Connection>)>> = const { RefCell::new(Vec::new()) };
}

#[cfg(browser)]
impl Database {
    /// This database's one connection, opened the first time.
    pub fn shared(&self) -> Result<Conn> {
        SHARED.with(|shared| {
            let mut shared = shared.borrow_mut();
            if let Some((_, conn)) = shared.iter().find(|(path, _)| *path == self.path) {
                return Ok(Conn::Shared(Rc::clone(conn)));
            }
            let conn = Rc::new(Connection::open(&self.path)?);
            shared.push((self.path.clone(), Rc::clone(&conn)));
            Ok(Conn::Shared(conn))
        })
    }

    /// Closes this database's connection, so its file can be let go or
    /// removed.
    pub fn close(&self) {
        SHARED.with(|shared| shared.borrow_mut().retain(|(path, _)| *path != self.path));
    }
}

/// A connection for one operation: its own, or the one a command pinned.
pub enum Conn {
    Own(Connection),
    Shared(Rc<Connection>),
}

impl Deref for Conn {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Conn::Own(conn) => conn,
            Conn::Shared(conn) => conn,
        }
    }
}

impl From<Connection> for Conn {
    fn from(conn: Connection) -> Self {
        Conn::Own(conn)
    }
}

/// One open database file.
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

    /// Whether a transaction is open on this connection.
    #[cfg(browser)]
    pub fn in_transaction(&self) -> bool {
        !self.raw.is_autocommit()
    }

    /// Replaces this database with a copy of `source` in one backup step,
    /// which holds the write lock on this file for the whole copy: other
    /// connections see the old data or the new, never a mix. `false` when
    /// the lock stayed taken for longer than `give_up_after`.
    #[cfg(not(browser))]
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

    #[cfg(not(browser))]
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

    /// A transaction on this connection. Inside another one it is a
    /// savepoint of it: committing keeps its changes for the outer one to
    /// commit, rolling back undoes only its own. A command runs the core's
    /// own writes this way, inside its one transaction (`commands`).
    pub fn transaction(&self) -> Result<Transaction<'_>> {
        self.transaction_with_behavior(TransactionBehavior::Deferred)
    }

    pub fn transaction_with_behavior(
        &self,
        behavior: TransactionBehavior,
    ) -> Result<Transaction<'_>> {
        if !self.raw.is_autocommit() {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let name = format!("tasknotes_{}", NEXT.fetch_add(1, Ordering::Relaxed));
            self.raw.execute_batch(&format!("SAVEPOINT {name}"))?;
            return Ok(Transaction {
                conn: self,
                savepoint: Some(name),
                open: true,
            });
        }
        self.raw.execute_batch(match behavior {
            TransactionBehavior::Deferred => "BEGIN DEFERRED",
            TransactionBehavior::Immediate => "BEGIN IMMEDIATE",
            TransactionBehavior::Exclusive => "BEGIN EXCLUSIVE",
        })?;
        Ok(Transaction {
            conn: self,
            savepoint: None,
            open: true,
        })
    }

    /// `body` in one write transaction, committed when it returns `Ok`: the
    /// same call as on a Durable Object, so a test can take the online path
    /// on both.
    pub fn write_transaction<T, E: From<Error>>(
        &self,
        body: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = self.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = body(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    /// Runs `f` as one unit. On a file each write transaction inside already
    /// is one; the boundary only matters on a Durable Object.
    pub fn boundary<T, E: From<Error>>(&self, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        f()
    }
}

/// A write or read transaction: commit it, or dropping it rolls it back.
/// The outermost one is `BEGIN … COMMIT`, any inside it a savepoint.
pub struct Transaction<'conn> {
    conn: &'conn Connection,
    savepoint: Option<String>,
    open: bool,
}

impl Transaction<'_> {
    pub fn commit(mut self) -> Result<()> {
        super::check_deferred_foreign_keys(self.conn)?;
        self.open = false;
        match &self.savepoint {
            Some(name) => self.conn.raw.execute_batch(&format!("RELEASE {name}"))?,
            None => self.conn.raw.execute_batch("COMMIT")?,
        }
        Ok(())
    }

    pub fn rollback(mut self) -> Result<()> {
        self.open = false;
        self.undo()
    }

    fn undo(&self) -> Result<()> {
        match &self.savepoint {
            Some(name) => self
                .conn
                .raw
                .execute_batch(&format!("ROLLBACK TO {name}; RELEASE {name}"))?,
            // SQLite may already have rolled back after some failures.
            None if self.conn.raw.is_autocommit() => {}
            None => self.conn.raw.execute_batch("ROLLBACK")?,
        }
        Ok(())
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if self.open {
            // Nothing to report to: a failed rollback leaves the connection
            // in a transaction, which the next statement on it reveals.
            let _ = self.undo();
        }
    }
}

impl Deref for Transaction<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}
