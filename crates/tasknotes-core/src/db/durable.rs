//! The Durable Object backend: each Account's database is the SQLite storage
//! of its Durable Object (ADR 0015). The Worker hands the core its
//! `ctx.storage`; the core reaches it through the few bindings below, not
//! through workers-rs, so the core does not follow that crate's versions.
//!
//! What differs from SQLite on a file, all measured in Ticket 01 Step 0:
//! - A transaction runs around a closure (`transactionSync`); nested ones
//!   are savepoints. `BEGIN`, `COMMIT` and `SAVEPOINT` are refused.
//! - Every JavaScript number binds as REAL, and a BigInt is refused, so an
//!   integer is bound as its decimal text and written `CAST(?N AS INTEGER)`.
//! - `PRAGMA user_version` is refused: the version lives in `schema_meta`.
//! - A key left broken at commit resets the object, so deferred keys are
//!   checked before the callback returns.
//! - A panic inside `transactionSync` rolls back but hangs the request: no
//!   code here unwraps or panics (the Worker still guards the request).

use std::ops::Deref;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use super::{Error, ErrorCode, Outcome, Result, TransactionBehavior, Value};

#[wasm_bindgen]
extern "C" {
    /// The Durable Object's `ctx.storage`.
    #[wasm_bindgen(extends = js_sys::Object)]
    #[derive(Clone)]
    pub type DurableStorage;

    #[wasm_bindgen(method, getter)]
    fn sql(this: &DurableStorage) -> SqlStorage;

    /// Runs the callback in one SQLite transaction: commits when it returns,
    /// rolls back and rethrows when it throws. JavaScript holds the closure
    /// only for the length of the call, so it may borrow Rust state.
    #[wasm_bindgen(method, catch, js_name = transactionSync)]
    fn transaction_sync(
        this: &DurableStorage,
        callback: &mut dyn FnMut() -> std::result::Result<JsValue, JsValue>,
    ) -> std::result::Result<JsValue, JsValue>;

    #[wasm_bindgen(extends = js_sys::Object)]
    #[derive(Clone)]
    type SqlStorage;

    #[wasm_bindgen(method, catch, variadic)]
    fn exec(
        this: &SqlStorage,
        query: &str,
        bindings: &js_sys::Array,
    ) -> std::result::Result<SqlCursor, JsValue>;

    #[wasm_bindgen(extends = js_sys::Object)]
    type SqlCursor;

    /// Rows as arrays, in column order.
    #[wasm_bindgen(method)]
    fn raw(this: &SqlCursor) -> js_sys::Object;

    #[wasm_bindgen(method, getter, js_name = columnNames)]
    fn column_names(this: &SqlCursor) -> js_sys::Array;
}

/// The thrown value that rolls back a rehearsal; never shown to anyone.
const REHEARSAL: &str = "tasknotes: rehearsal rolled back";

fn js_message(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

fn from_js(error: &JsValue) -> Error {
    let message = js_message(error);
    let code = if message.contains("constraint failed") {
        ErrorCode::Constraint
    } else {
        ErrorCode::Other
    };
    Error::Sqlite { code, message }
}

fn to_js(value: &Value) -> JsValue {
    match value {
        Value::Null => JsValue::NULL,
        // Exact for every i64; the statement casts it back (rule 4).
        Value::Integer(i) => JsValue::from_str(&i.to_string()),
        Value::Real(f) => JsValue::from_f64(*f),
        Value::Text(s) => JsValue::from_str(s),
        Value::Blob(b) => js_sys::Uint8Array::from(b.as_slice()).buffer().into(),
    }
}

fn from_js_value(value: JsValue, index: usize) -> Result<Value> {
    if value.is_null() || value.is_undefined() {
        return Ok(Value::Null);
    }
    if let Some(f) = value.as_f64() {
        // The Durable Object gives INTEGER and REAL alike as a number; an
        // integral one in the safe range is read as an integer.
        if f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_991.0 {
            return Ok(Value::Integer(f as i64));
        }
        return Ok(Value::Real(f));
    }
    if let Some(s) = value.as_string() {
        return Ok(Value::Text(s));
    }
    if let Some(buffer) = value.dyn_ref::<js_sys::ArrayBuffer>() {
        return Ok(Value::Blob(js_sys::Uint8Array::new(buffer).to_vec()));
    }
    Err(Error::FromValueFailure {
        index,
        message: format!("unexpected value {value:?}"),
    })
}

/// The database of one Durable Object.
#[derive(Clone)]
pub struct Database {
    storage: DurableStorage,
    sql: SqlStorage,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Database(Durable Object)")
    }
}

impl Database {
    /// `storage` is the Durable Object's `ctx.storage`.
    pub fn from_storage(storage: JsValue) -> Self {
        let storage: DurableStorage = storage.unchecked_into();
        let sql = storage.sql();
        Self { storage, sql }
    }

    pub fn connect(&self) -> Result<Connection> {
        Ok(Connection { db: self.clone() })
    }
}

/// A handle on the Durable Object's database for one operation.
pub struct Connection {
    db: Database,
}

impl Connection {
    pub(super) fn run(&self, sql: &str, values: Vec<Value>) -> Result<Outcome> {
        let sql = super::placeholders::cast_integer_parameters(sql, |index| {
            matches!(values.get(index.wrapping_sub(1)), Some(Value::Integer(_)))
        });
        let bindings: js_sys::Array = values.iter().map(to_js).collect();
        let cursor = self.db.sql.exec(&sql, &bindings).map_err(|e| from_js(&e))?;
        let columns = cursor.column_names().length() as usize;
        let mut rows = Vec::new();
        let iterator = js_sys::try_iter(&cursor.raw())
            .map_err(|e| from_js(&e))?
            .ok_or_else(|| Error::Sqlite {
                code: ErrorCode::Other,
                message: "the cursor is not iterable".into(),
            })?;
        for row in iterator {
            let row: js_sys::Array = row.map_err(|e| from_js(&e))?.unchecked_into();
            let mut values = Vec::with_capacity(columns);
            for (index, value) in row.iter().enumerate() {
                values.push(from_js_value(value, index)?);
            }
            rows.push(values);
        }
        let changes = if columns == 0 {
            let changed = self
                .db
                .sql
                .exec("SELECT changes()", &js_sys::Array::new())
                .map_err(|e| from_js(&e))?;
            let first = js_sys::try_iter(&changed.raw())
                .map_err(|e| from_js(&e))?
                .and_then(|mut rows| rows.next())
                .transpose()
                .map_err(|e| from_js(&e))?
                .map(|row| js_sys::Array::from(&row).get(0))
                .and_then(|n| n.as_f64())
                .unwrap_or(0.0);
            first as usize
        } else {
            0
        };
        Ok(Outcome { rows, changes })
    }

    /// Runs each statement of `sql` in turn. The shipped migrations name
    /// their version with `PRAGMA user_version`, which is refused here; it
    /// is taken out and recorded in `schema_meta` instead.
    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        let (rest, version) = super::split_version_pragma(sql);
        if !rest.trim().is_empty() {
            self.db
                .sql
                .exec(&rest, &js_sys::Array::new())
                .map_err(|e| from_js(&e))?;
        }
        if let Some(version) = version {
            super::set_schema_version(self, version)?;
        }
        Ok(())
    }

    /// Foreign keys are on in every Durable Object.
    pub fn enable_foreign_keys(&self) -> Result<()> {
        Ok(())
    }

    pub fn defer_foreign_keys(&self) -> Result<()> {
        self.execute_batch("PRAGMA defer_foreign_keys = ON")
    }

    /// A Durable Object runs one request at a time, so no connection needs
    /// to be read-only to keep writes behind the Restore Epoch check:
    /// every write goes through `TaskStore::write`.
    pub fn set_query_only(&self, _on: bool) -> Result<()> {
        Ok(())
    }

    pub(crate) fn legacy_user_version(&self) -> Result<i64> {
        Ok(0)
    }

    pub(crate) fn set_legacy_user_version(&self, _version: i64) -> Result<()> {
        Ok(())
    }

    /// A read transaction: one request runs alone in its Durable Object, so
    /// reads are consistent without one. A write needs `write_transaction`;
    /// one made here is kept only if a `boundary` around it succeeds.
    pub fn transaction(&mut self) -> Result<Transaction<'_>> {
        Ok(Transaction { conn: self })
    }

    pub fn transaction_with_behavior(
        &mut self,
        _behavior: TransactionBehavior,
    ) -> Result<Transaction<'_>> {
        self.transaction()
    }
}

/// A transaction on a Durable Object. Commit and rollback are decided by
/// the `transactionSync` around it, not here.
pub struct Transaction<'conn> {
    conn: &'conn Connection,
}

impl Transaction<'_> {
    pub fn commit(self) -> Result<()> {
        super::check_deferred_foreign_keys(self.conn)
    }

    pub fn rollback(self) -> Result<()> {
        Ok(())
    }
}

impl Deref for Transaction<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Connection {
    /// `body` in one transaction, committed when it returns `Ok`.
    pub fn write_transaction<T, E: From<Error>>(
        &self,
        body: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = Transaction { conn: self };
        self.db.in_transaction_sync(
            || {
                let value = body(&tx)?;
                super::check_deferred_foreign_keys(self)?;
                Ok(value)
            },
            false,
        )
    }

    /// `body` in one transaction that is always rolled back.
    pub fn rehearse_transaction<T, E: From<Error>>(
        &self,
        body: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = Transaction { conn: self };
        self.db.in_transaction_sync(|| body(&tx), true)
    }
}

impl Database {
    /// Runs `f` in one `transactionSync`: everything it writes commits when
    /// it returns `Ok` and rolls back when it returns `Err`.
    pub fn boundary<T, E: From<Error>>(&self, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        self.in_transaction_sync(f, false)
    }

    pub(crate) fn in_transaction_sync<T, E: From<Error>>(
        &self,
        f: impl FnOnce() -> Result<T, E>,
        always_roll_back: bool,
    ) -> Result<T, E> {
        let mut f = Some(f);
        let mut out: Option<Result<T, E>> = None;
        let mut callback = || -> std::result::Result<JsValue, JsValue> {
            let Some(f) = f.take() else {
                return Err(JsValue::from_str("transactionSync ran its callback twice"));
            };
            let result = f();
            let keep = result.is_ok() && !always_roll_back;
            out = Some(result);
            if keep {
                Ok(JsValue::UNDEFINED)
            } else {
                Err(JsValue::from_str(REHEARSAL))
            }
        };
        let ran = self.storage.transaction_sync(&mut callback);
        match (ran, out) {
            (Ok(_), Some(result)) => result,
            // Rolled back: by the body's own error, or a rehearsal.
            (Err(_), Some(Err(error))) => Err(error),
            (Err(thrown), Some(Ok(value))) => {
                if always_roll_back && thrown.as_string().as_deref() == Some(REHEARSAL) {
                    Ok(value)
                } else {
                    // The body succeeded and the commit failed.
                    Err(E::from(from_js(&thrown)))
                }
            }
            (Ok(_), None) => Err(E::from(Error::Sqlite {
                code: ErrorCode::Other,
                message: "transactionSync returned without running its callback".into(),
            })),
            (Err(thrown), None) => Err(E::from(from_js(&thrown))),
        }
    }
}
