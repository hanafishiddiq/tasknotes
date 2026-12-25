//! The storage seam (ADR 0015). Every SQL statement of the core goes through
//! this module; no other module names rusqlite or the Durable Object's
//! `SqlStorage`.
//!
//! Two backends sit behind one small interface:
//! - `native`: rusqlite, for the desktop's Device Copy, the CLI, MCP, tests,
//!   the one-time move into an Account, and (feature `browser`) the
//!   website's Device Copy, with SQLite compiled into the wasm;
//! - `durable` (wasm32 without `browser`): the Durable Object's SQLite
//!   storage, for each Account's database online.
//!
//! The interface keeps rusqlite's shape (`Connection`, `Transaction`,
//! `params!`, `Row::get`, `OptionalExtension`) so the core reads the same on
//! both. Rows are read whole before the caller sees them.
//!
//! Durable Object limits hold on both backends: native connections get the
//! same 100 bound parameters, 5 compound SELECT terms and 50-byte LIKE
//! patterns, so the native test suite catches any statement that would fail
//! online (Ticket 01, Step 0).

use std::marker::PhantomData;

#[cfg(not(durable_object))]
mod native;
#[cfg(not(durable_object))]
pub use native::{Conn, Connection, Database, Transaction};

#[cfg(durable_object)]
mod durable;
#[cfg(durable_object)]
pub use durable::{Connection, Database, Transaction};
/// A connection for one operation. On a Durable Object every connection
/// already shares the one storage, so nothing needs pinning.
#[cfg(durable_object)]
pub struct Conn(Connection);

#[cfg(durable_object)]
impl std::ops::Deref for Conn {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.0
    }
}

#[cfg(durable_object)]
impl From<Connection> for Conn {
    fn from(conn: Connection) -> Self {
        Conn(conn)
    }
}

pub mod placeholders;

/// The most bound parameters one statement may carry: the Durable Object's limit.
pub const MAX_PARAMETERS: usize = 100;
/// The most terms one compound SELECT may have: the Durable Object's limit.
pub const MAX_COMPOUND_SELECT: usize = 5;
/// The longest LIKE or GLOB pattern, in bytes: the Durable Object's limit.
pub const MAX_LIKE_PATTERN_BYTES: usize = 50;

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// One SQLite value, bound or read.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Value {
    fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Integer(_) => "integer",
            Value::Real(_) => "real",
            Value::Text(_) => "text",
            Value::Blob(_) => "blob",
        }
    }
}

/// A Rust value that can be bound to a statement.
pub trait ToValue {
    fn to_value(&self) -> Result<Value>;
}

impl<T: ToValue + ?Sized> ToValue for &T {
    fn to_value(&self) -> Result<Value> {
        (**self).to_value()
    }
}

impl<T: ToValue> ToValue for Option<T> {
    fn to_value(&self) -> Result<Value> {
        match self {
            Some(value) => value.to_value(),
            None => Ok(Value::Null),
        }
    }
}

impl ToValue for Value {
    fn to_value(&self) -> Result<Value> {
        Ok(self.clone())
    }
}

impl ToValue for str {
    fn to_value(&self) -> Result<Value> {
        Ok(Value::Text(self.to_owned()))
    }
}

impl ToValue for String {
    fn to_value(&self) -> Result<Value> {
        Ok(Value::Text(self.clone()))
    }
}

impl ToValue for std::borrow::Cow<'_, str> {
    fn to_value(&self) -> Result<Value> {
        Ok(Value::Text(self.to_string()))
    }
}

impl ToValue for [u8] {
    fn to_value(&self) -> Result<Value> {
        Ok(Value::Blob(self.to_vec()))
    }
}

impl ToValue for Vec<u8> {
    fn to_value(&self) -> Result<Value> {
        Ok(Value::Blob(self.clone()))
    }
}

impl ToValue for bool {
    fn to_value(&self) -> Result<Value> {
        Ok(Value::Integer(i64::from(*self)))
    }
}

impl ToValue for f64 {
    fn to_value(&self) -> Result<Value> {
        Ok(Value::Real(*self))
    }
}

macro_rules! integer_to_value {
    ($($t:ty),*) => {$(
        impl ToValue for $t {
            fn to_value(&self) -> Result<Value> {
                i64::try_from(*self)
                    .map(Value::Integer)
                    .map_err(|_| Error::ToValueFailure(format!("{} does not fit in an integer", self)))
            }
        }
    )*};
}
integer_to_value!(i8, i16, i32, i64, u8, u16, u32, u64, usize, isize);

/// A Rust value that can be read from a column.
pub trait FromValue: Sized {
    fn from_value(value: &Value, index: usize) -> Result<Self>;
}

fn wrong_type<T>(value: &Value, index: usize, wanted: &'static str) -> Result<T> {
    Err(Error::InvalidColumnType {
        index,
        wanted,
        found: value.type_name(),
    })
}

impl FromValue for Value {
    fn from_value(value: &Value, _index: usize) -> Result<Self> {
        Ok(value.clone())
    }
}

impl<T: FromValue> FromValue for Option<T> {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Null => Ok(None),
            other => T::from_value(other, index).map(Some),
        }
    }
}

impl FromValue for i64 {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Integer(i) => Ok(*i),
            // The Durable Object hands every number over as a JavaScript
            // number; an integral one in the safe range is an integer.
            Value::Real(f) if f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_991.0 => {
                Ok(*f as i64)
            }
            other => wrong_type(other, index, "integer"),
        }
    }
}

macro_rules! integer_from_value {
    ($($t:ty),*) => {$(
        impl FromValue for $t {
            fn from_value(value: &Value, index: usize) -> Result<Self> {
                let wide = i64::from_value(value, index)?;
                <$t>::try_from(wide).map_err(|_| Error::FromValueFailure {
                    index,
                    message: format!("{wide} is out of range"),
                })
            }
        }
    )*};
}
integer_from_value!(i8, i16, i32, u8, u16, u32, u64, usize, isize);

impl FromValue for bool {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        Ok(i64::from_value(value, index)? != 0)
    }
}

impl FromValue for f64 {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Real(f) => Ok(*f),
            Value::Integer(i) => Ok(*i as f64),
            other => wrong_type(other, index, "real"),
        }
    }
}

impl FromValue for String {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Text(s) => Ok(s.clone()),
            other => wrong_type(other, index, "text"),
        }
    }
}

impl FromValue for Vec<u8> {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Blob(b) => Ok(b.clone()),
            other => wrong_type(other, index, "blob"),
        }
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// What kind of failure a storage error is, as far as the core cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// Another process holds the database (native only).
    Busy,
    /// A CHECK, UNIQUE, NOT NULL or foreign-key constraint refused the change.
    Constraint,
    /// Anything else.
    Other,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("query returned no rows")]
    QueryReturnedNoRows,
    #[error("column {index} holds {found}, not {wanted}")]
    InvalidColumnType {
        index: usize,
        wanted: &'static str,
        found: &'static str,
    },
    #[error("column {index} has an invalid value: {message}")]
    FromValueFailure { index: usize, message: String },
    #[error("column index {0} is out of range")]
    InvalidColumnIndex(usize),
    #[error("cannot bind value: {0}")]
    ToValueFailure(String),
    #[error("statement takes {expected} parameters, {given} given")]
    InvalidParameterCount { expected: usize, given: usize },
    /// A write transaction was dropped without commit after it wrote. The
    /// Durable Object cannot undo it on its own, so the whole operation fails.
    #[error("a write transaction ended without commit after writing")]
    UncommittedWrites,
    #[error("{message}")]
    Sqlite { code: ErrorCode, message: String },
}

impl Error {
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Error::Sqlite { code, .. } => Some(*code),
            _ => None,
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `.optional()` on a single-row read: no row is `None`, not an error.
pub trait OptionalExtension<T> {
    fn optional(self) -> Result<Option<T>>;
}

impl<T> OptionalExtension<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

/// What a statement can be bound with.
pub trait Params {
    fn into_values(self) -> Result<Vec<Value>>;
}

impl Params for &[&dyn ToValue] {
    fn into_values(self) -> Result<Vec<Value>> {
        self.iter().map(|p| p.to_value()).collect()
    }
}

impl Params for () {
    fn into_values(self) -> Result<Vec<Value>> {
        Ok(Vec::new())
    }
}

impl Params for [&dyn ToValue; 0] {
    fn into_values(self) -> Result<Vec<Value>> {
        Ok(Vec::new())
    }
}

// Arrays of one type, by length, so a bare `[]` still means no parameters.
macro_rules! array_params {
    ($($n:literal),*) => {$(
        impl<T: ToValue> Params for [T; $n] {
            fn into_values(self) -> Result<Vec<Value>> {
                self.iter().map(|p| p.to_value()).collect()
            }
        }
    )*};
}
array_params!(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16);

impl<T: ToValue + ?Sized, const N: usize> Params for &[&T; N] {
    fn into_values(self) -> Result<Vec<Value>> {
        self.iter().map(|p| p.to_value()).collect()
    }
}

/// Binds every item of an iterator, in order.
pub struct ParamsFromIter<I>(I);

pub fn params_from_iter<I>(iter: I) -> ParamsFromIter<I>
where
    I: IntoIterator,
    I::Item: ToValue,
{
    ParamsFromIter(iter)
}

impl<I> Params for ParamsFromIter<I>
where
    I: IntoIterator,
    I::Item: ToValue,
{
    fn into_values(self) -> Result<Vec<Value>> {
        self.0.into_iter().map(|p| p.to_value()).collect()
    }
}

/// `params![a, b]`: bind values of different types, like rusqlite's macro.
#[macro_export]
macro_rules! db_params {
    () => {
        &[] as &[&dyn $crate::db::ToValue]
    };
    ($($param:expr),+ $(,)?) => {
        &[$(&$param as &dyn $crate::db::ToValue),+] as &[&dyn $crate::db::ToValue]
    };
}
pub use crate::db_params as params;

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

/// One row, read whole.
#[derive(Debug, Clone)]
pub struct Row<'stmt> {
    values: Vec<Value>,
    _statement: PhantomData<&'stmt ()>,
}

impl Row<'_> {
    pub(crate) fn new(values: Vec<Value>) -> Self {
        Self {
            values,
            _statement: PhantomData,
        }
    }

    pub fn get<I: RowIndex, T: FromValue>(&self, index: I) -> Result<T> {
        let index = index.index();
        let value = self
            .values
            .get(index)
            .ok_or(Error::InvalidColumnIndex(index))?;
        T::from_value(value, index)
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// A column position.
pub trait RowIndex {
    fn index(&self) -> usize;
}

impl RowIndex for usize {
    fn index(&self) -> usize {
        *self
    }
}

/// What one statement produced.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub rows: Vec<Vec<Value>>,
    /// Rows the statement inserted, updated or deleted.
    pub changes: usize,
}

/// The rows of `Statement::query`, read one at a time.
pub struct Rows<'stmt> {
    rows: std::vec::IntoIter<Vec<Value>>,
    current: Option<Row<'stmt>>,
}

impl<'stmt> Rows<'stmt> {
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<&Row<'stmt>>> {
        self.current = self.rows.next().map(Row::new);
        Ok(self.current.as_ref())
    }
}

/// The mapped rows of `Statement::query_map`.
pub type MappedRows<T> = std::vec::IntoIter<Result<T>>;

/// Transaction kinds, as rusqlite names them. Only the native backend
/// distinguishes them; a Durable Object runs one request at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionBehavior {
    Deferred,
    Immediate,
    Exclusive,
}

// ---------------------------------------------------------------------------
// Statements and the shared reading API
// ---------------------------------------------------------------------------

/// A statement to run on one connection. It is compiled when it runs; the
/// native backend keeps compiled statements in its cache.
pub struct Statement<'conn> {
    conn: &'conn Connection,
    sql: String,
}

impl<'conn> Statement<'conn> {
    pub fn execute<P: Params>(&mut self, params: P) -> Result<usize> {
        self.conn.execute(&self.sql, params)
    }

    pub fn query<P: Params>(&mut self, params: P) -> Result<Rows<'_>> {
        let outcome = self.conn.run(&self.sql, params.into_values()?)?;
        Ok(Rows {
            rows: outcome.rows.into_iter(),
            current: None,
        })
    }

    pub fn query_map<T, P, F>(&mut self, params: P, f: F) -> Result<MappedRows<T>>
    where
        P: Params,
        F: FnMut(&Row<'_>) -> Result<T>,
    {
        self.conn.query_map(&self.sql, params, f)
    }

    pub fn query_row<T, P, F>(&mut self, params: P, f: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> Result<T>,
    {
        self.conn.query_row(&self.sql, params, f)
    }

    pub fn exists<P: Params>(&mut self, params: P) -> Result<bool> {
        Ok(!self
            .conn
            .run(&self.sql, params.into_values()?)?
            .rows
            .is_empty())
    }
}

impl Connection {
    /// Runs one statement and returns how many rows it changed.
    pub fn execute<P: Params>(&self, sql: &str, params: P) -> Result<usize> {
        Ok(self.run(sql, params.into_values()?)?.changes)
    }

    /// Reads the first row; no row is `QueryReturnedNoRows`.
    pub fn query_row<T, P, F>(&self, sql: &str, params: P, f: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> Result<T>,
    {
        let outcome = self.run(sql, params.into_values()?)?;
        let first = outcome
            .rows
            .into_iter()
            .next()
            .ok_or(Error::QueryReturnedNoRows)?;
        f(&Row::new(first))
    }

    fn query_map<T, P, F>(&self, sql: &str, params: P, mut f: F) -> Result<MappedRows<T>>
    where
        P: Params,
        F: FnMut(&Row<'_>) -> Result<T>,
    {
        let outcome = self.run(sql, params.into_values()?)?;
        Ok(outcome
            .rows
            .into_iter()
            .map(|values| f(&Row::new(values)))
            .collect::<Vec<_>>()
            .into_iter())
    }

    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        Ok(Statement {
            conn: self,
            sql: sql.to_owned(),
        })
    }

    pub fn prepare_cached(&self, sql: &str) -> Result<Statement<'_>> {
        self.prepare(sql)
    }

    /// Whether a table or view of this name exists.
    pub fn has_table(&self, name: &str) -> Result<bool> {
        self.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?1",
            params![name],
            |row| row.get::<_, i64>(0),
        )
        .map(|n| n > 0)
    }
}

// ---------------------------------------------------------------------------
// Schema version (ADR 0015: a table, because a Durable Object refuses
// `PRAGMA user_version`)
// ---------------------------------------------------------------------------

/// The table that holds the schema version from v29 on.
pub const SCHEMA_META_SQL: &str =
    "CREATE TABLE schema_meta (id INTEGER PRIMARY KEY CHECK (id = 1), version INTEGER NOT NULL)";

/// The schema version a database is at: `schema_meta` once it exists, else
/// the version an older native file kept in `PRAGMA user_version`, else 0.
pub fn schema_version(conn: &Connection) -> Result<i64> {
    let legacy = conn.legacy_user_version()?;
    if conn.has_table("schema_meta")? {
        let meta: i64 = conn
            .query_row("SELECT version FROM schema_meta WHERE id = 1", (), |row| {
                row.get(0)
            })
            .optional()?
            .unwrap_or(0);
        // A file is as new as the newest version it records, so one an
        // older Tasknotes would read as newer is refused here too. A Durable
        // Object has no `user_version` (0).
        return Ok(meta.max(legacy));
    }
    Ok(legacy)
}

/// The migrations up to v28 end their SQL with `PRAGMA user_version = N;`,
/// which a Durable Object refuses. The SQL stays as it shipped; a backend
/// that cannot run the pragma takes it out here and records the version
/// with `set_schema_version` instead. Returns the SQL without the pragma
/// and the version it named, if any.
pub fn split_version_pragma(sql: &str) -> (std::borrow::Cow<'_, str>, Option<i64>) {
    const PRAGMA: &str = "PRAGMA user_version = ";
    let Some(start) = sql.find(PRAGMA) else {
        return (std::borrow::Cow::Borrowed(sql), None);
    };
    let digits_from = start + PRAGMA.len();
    let digits_len = sql[digits_from..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    let Ok(version) = sql[digits_from..digits_from + digits_len].parse() else {
        return (std::borrow::Cow::Borrowed(sql), None);
    };
    let mut end = digits_from + digits_len;
    if sql[end..].starts_with(';') {
        end += 1;
    }
    let rest = format!("{}{}", &sql[..start], &sql[end..]);
    (std::borrow::Cow::Owned(rest), Some(version))
}

/// Keys whose check `defer_foreign_keys` put off are checked before the
/// transaction commits. A Durable Object resets itself when a deferred key
/// is still broken at commit (Ticket 01, Step 0, rule 1), so the core
/// refuses the change first, with the error SQLite gives, on both backends.
pub(crate) fn check_deferred_foreign_keys(conn: &Connection) -> Result<()> {
    let deferred: i64 = conn.query_row("PRAGMA defer_foreign_keys", (), |row| row.get(0))?;
    if deferred == 0 {
        return Ok(());
    }
    if conn
        .run("PRAGMA foreign_key_check", Vec::new())?
        .rows
        .is_empty()
    {
        return Ok(());
    }
    Err(Error::Sqlite {
        code: ErrorCode::Constraint,
        message: "FOREIGN KEY constraint failed".into(),
    })
}

/// Records that a migration reached `version`, inside its transaction.
pub fn set_schema_version(conn: &Connection, version: i64) -> Result<()> {
    conn.set_legacy_user_version(version)?;
    if conn.has_table("schema_meta")? {
        conn.execute(
            "INSERT INTO schema_meta (id, version) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET version = excluded.version",
            params![version],
        )?;
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn the_version_pragma_is_taken_out_of_shipped_migration_sql() {
        let (rest, version) = split_version_pragma(
            "ALTER TABLE tasks ADD COLUMN x TEXT;\n         PRAGMA user_version = 17;",
        );
        assert_eq!(version, Some(17));
        assert_eq!(rest, "ALTER TABLE tasks ADD COLUMN x TEXT;\n         ");
        let (alone, version) = split_version_pragma("PRAGMA user_version = 8;");
        assert_eq!((alone.as_ref(), version), ("", Some(8)));
        let (same, version) = split_version_pragma("CREATE TABLE t (a)");
        assert_eq!((same.as_ref(), version), ("CREATE TABLE t (a)", None));
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM t", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn a_transaction_inside_another_is_a_savepoint() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (a)").unwrap();
        let outer = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        outer.execute("INSERT INTO t VALUES (1)", []).unwrap();
        let kept = outer.transaction().unwrap();
        kept.execute("INSERT INTO t VALUES (2)", []).unwrap();
        kept.commit().unwrap();
        let undone = outer.transaction().unwrap();
        undone.execute("INSERT INTO t VALUES (3)", []).unwrap();
        let deeper = undone.transaction().unwrap();
        deeper.execute("INSERT INTO t VALUES (4)", []).unwrap();
        deeper.commit().unwrap();
        undone.rollback().unwrap();
        let dropped = outer.transaction().unwrap();
        dropped.execute("INSERT INTO t VALUES (5)", []).unwrap();
        drop(dropped);
        assert_eq!(count(&outer), 2);
        outer.commit().unwrap();
        assert_eq!(count(&conn), 2);
    }

    #[test]
    fn rolling_back_the_outer_transaction_undoes_what_inner_ones_kept() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (a)").unwrap();
        let outer = conn.transaction().unwrap();
        let inner = outer.transaction().unwrap();
        inner.execute("INSERT INTO t VALUES (1)", []).unwrap();
        inner.commit().unwrap();
        outer.rollback().unwrap();
        assert_eq!(count(&conn), 0);
        // The connection is usable again for a new top-level transaction.
        let again = conn.transaction().unwrap();
        again.execute("INSERT INTO t VALUES (1)", []).unwrap();
        again.commit().unwrap();
        assert_eq!(count(&conn), 1);
    }

    #[test]
    fn a_broken_key_is_refused_when_an_inner_transaction_commits() {
        let conn = keyed();
        let outer = conn.transaction().unwrap();
        let inner = outer.transaction().unwrap();
        inner.defer_foreign_keys().unwrap();
        inner
            .execute("UPDATE tags SET name = 'b' WHERE name = 'a'", [])
            .unwrap();
        let refused = inner.commit().unwrap_err();
        assert!(matches!(
            refused,
            Error::Sqlite {
                code: ErrorCode::Constraint,
                ..
            }
        ));
        drop(outer);
        let name: String = conn
            .query_row("SELECT name FROM tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(name, "a");
    }

    fn keyed() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.enable_foreign_keys().unwrap();
        conn.execute_batch(
            "CREATE TABLE tags (name TEXT PRIMARY KEY);
             CREATE TABLE task_tags (tag_name TEXT NOT NULL REFERENCES tags(name));
             INSERT INTO tags VALUES ('a');
             INSERT INTO task_tags VALUES ('a');",
        )
        .unwrap();
        conn
    }

    #[test]
    fn a_key_left_broken_after_deferring_is_refused_before_commit() {
        let conn = keyed();
        let tx = conn.transaction().unwrap();
        tx.defer_foreign_keys().unwrap();
        tx.execute("UPDATE task_tags SET tag_name = 'b'", ())
            .unwrap();
        let error = tx.commit().unwrap_err();
        assert_eq!(error.code(), Some(ErrorCode::Constraint), "{error}");
        let kept: String = conn
            .query_row("SELECT tag_name FROM task_tags", (), |r| r.get(0))
            .unwrap();
        assert_eq!(kept, "a", "the change was rolled back");
    }

    #[test]
    fn a_key_mended_before_commit_commits() {
        let conn = keyed();
        let tx = conn.transaction().unwrap();
        tx.defer_foreign_keys().unwrap();
        tx.execute("UPDATE task_tags SET tag_name = 'b'", ())
            .unwrap();
        tx.execute("UPDATE tags SET name = 'b'", ()).unwrap();
        tx.commit().unwrap();
        let moved: String = conn
            .query_row("SELECT tag_name FROM task_tags", (), |r| r.get(0))
            .unwrap();
        assert_eq!(moved, "b");
    }

    #[test]
    fn native_connections_carry_the_durable_object_limits() {
        let conn = Connection::open_in_memory().unwrap();
        let marks = vec!["?"; MAX_PARAMETERS + 1].join(",");
        let values: Vec<i64> = (0..=MAX_PARAMETERS as i64).collect();
        let too_many = conn.execute(&format!("SELECT {marks}"), params_from_iter(values));
        assert!(too_many.is_err());
        let six = ["SELECT 1"; MAX_COMPOUND_SELECT + 1].join(" UNION ALL ");
        assert!(conn.query_row(&six, (), |r| r.get::<_, i64>(0)).is_err());
        let long = "x".repeat(MAX_LIKE_PATTERN_BYTES + 1);
        assert!(
            conn.query_row("SELECT 'a' LIKE ?1", params![long], |r| r.get::<_, i64>(0))
                .is_err()
        );
    }
}
