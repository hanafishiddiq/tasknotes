//! Batch 6 Ticket 01, Step 0: go/no-go probe.
//!
//! A throwaway Worker with one SQLite-backed Durable Object. It answers three
//! questions before the core is ported (ADR 0015):
//! 1. Does `transactionSync`, called from Rust through a hand-written
//!    wasm-bindgen binding over `Storage::as_raw()`, commit and roll back?
//! 2. Does FTS5 with `unicode61 remove_diacritics 2` work (prefix, accents,
//!    `snippet()`)?
//! 3. Do the core's v28 schema statements and queries fit the Durable Object
//!    limits?
//!
//! Every SQL statement goes through workers-rs `SqlStorage::exec`, the path the
//! ported core would use. Synthetic data only; never deployed to production.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;
use worker::*;

// ---------------------------------------------------------------------------
// The binding workers-rs 0.9.0 lacks.
// ---------------------------------------------------------------------------

#[wasm_bindgen]
extern "C" {
    /// The JavaScript `DurableObjectStorage`, seen only for `transactionSync`.
    #[wasm_bindgen(extends = js_sys::Object)]
    type SyncStorage;

    /// `ctx.storage.transactionSync(callback)`: runs `callback` synchronously
    /// inside a SQLite transaction; commits when it returns, rolls back and
    /// rethrows when it throws. The callback is a stack closure: it may borrow
    /// Rust state, because JavaScript only holds it for the length of the call.
    #[wasm_bindgen(method, catch, js_name = transactionSync)]
    fn transaction_sync(
        this: &SyncStorage,
        callback: &mut dyn FnMut() -> std::result::Result<JsValue, JsValue>,
    ) -> std::result::Result<JsValue, JsValue>;
}

/// Runs `body` in one transaction. `Err` from `body` rolls back everything
/// it wrote and comes back as `Err`.
fn transaction<T>(
    storage: &Storage,
    body: impl FnOnce() -> std::result::Result<T, String>,
) -> std::result::Result<T, String> {
    let raw: &SyncStorage = storage.as_raw().unchecked_ref();
    let mut body = Some(body);
    let mut out: Option<T> = None;
    let mut callback = || -> std::result::Result<JsValue, JsValue> {
        let body = body.take().ok_or_else(|| JsValue::from_str("called twice"))?;
        match body() {
            Ok(value) => {
                out = Some(value);
                Ok(JsValue::UNDEFINED)
            }
            Err(message) => Err(js_sys::Error::new(&message).into()),
        }
    };
    match raw.transaction_sync(&mut callback) {
        Ok(_) => out.ok_or_else(|| "transactionSync returned without running the body".into()),
        Err(error) => Err(js_error(&error)),
    }
}

fn js_error(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

// ---------------------------------------------------------------------------
// SQL through workers-rs.
// ---------------------------------------------------------------------------

fn to_sql_value(value: &Value) -> SqlStorageValue {
    match value {
        Value::Null => SqlStorageValue::Null,
        Value::Bool(b) => SqlStorageValue::Boolean(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => SqlStorageValue::Integer(i),
            None => SqlStorageValue::Float(n.as_f64().unwrap_or_default()),
        },
        Value::String(s) => SqlStorageValue::String(s.clone()),
        other => SqlStorageValue::String(other.to_string()),
    }
}

fn from_sql_value(value: SqlStorageValue) -> Value {
    match value {
        SqlStorageValue::Null => Value::Null,
        SqlStorageValue::Boolean(b) => json!(b),
        SqlStorageValue::Integer(i) => json!(i),
        SqlStorageValue::Float(f) => json!(f),
        SqlStorageValue::String(s) => json!(s),
        SqlStorageValue::Blob(b) => json!({ "blob_len": b.len() }),
    }
}

/// Runs one statement and reads every row as an array of values.
fn run(sql: &SqlStorage, query: &str, params: &[Value]) -> std::result::Result<Vec<Vec<Value>>, String> {
    let bindings: Vec<SqlStorageValue> = params.iter().map(to_sql_value).collect();
    let cursor = sql.exec(query, bindings).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for row in cursor.raw() {
        let row = row.map_err(|e| e.to_string())?;
        rows.push(row.into_iter().map(from_sql_value).collect());
    }
    Ok(rows)
}

fn count(sql: &SqlStorage, table: &str, tag: &str) -> i64 {
    run(sql, &format!("SELECT count(*) FROM {table} WHERE tag = ?"), &[json!(tag)])
        .ok()
        .and_then(|rows| rows.first().and_then(|r| r.first()).and_then(Value::as_i64))
        .unwrap_or(-1)
}

// ---------------------------------------------------------------------------
// Probes.
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct Statement {
    sql: String,
    #[serde(default)]
    params: Vec<Value>,
}

#[derive(Deserialize)]
struct ExecRequest {
    statements: Vec<Statement>,
    /// Wrap the whole batch in one `transactionSync`.
    #[serde(default)]
    in_transaction: bool,
    /// Keep at most this many rows per statement in the answer.
    #[serde(default = "default_row_limit")]
    row_limit: usize,
}

fn default_row_limit() -> usize {
    50
}

#[derive(Serialize)]
struct ExecResult {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rows: Option<Vec<Vec<Value>>>,
    row_count: usize,
}

fn exec_all(sql: &SqlStorage, request: &ExecRequest) -> Vec<ExecResult> {
    request
        .statements
        .iter()
        .map(|s| match run(sql, &s.sql, &s.params) {
            Ok(rows) => ExecResult {
                ok: true,
                error: None,
                row_count: rows.len(),
                rows: Some(rows.into_iter().take(request.row_limit).collect()),
            },
            Err(error) => ExecResult { ok: false, error: Some(error), rows: None, row_count: 0 },
        })
        .collect()
}

/// The `transactionSync` scenarios. Each names what it expects, then what it saw.
fn transaction_probe(storage: &Storage) -> Value {
    let sql = storage.sql();
    let setup = run(
        &sql,
        "CREATE TABLE IF NOT EXISTS probe (id TEXT PRIMARY KEY NOT NULL, tag TEXT NOT NULL)",
        &[],
    );
    let parent = run(
        &sql,
        "CREATE TABLE IF NOT EXISTS fk_parent (name TEXT PRIMARY KEY NOT NULL, tag TEXT NOT NULL)",
        &[],
    )
    .and_then(|_| {
        run(
            &sql,
            "CREATE TABLE IF NOT EXISTS fk_child (id TEXT PRIMARY KEY NOT NULL, tag TEXT NOT NULL,
               parent_name TEXT NOT NULL REFERENCES fk_parent(name) ON UPDATE RESTRICT ON DELETE RESTRICT)",
            &[],
        )
    });
    let insert = |id: &str, tag: &str| -> std::result::Result<(), String> {
        run(&sql, "INSERT INTO probe (id, tag) VALUES (?, ?)", &[json!(id), json!(tag)]).map(|_| ())
    };

    // 1. Success commits.
    let commit = transaction(storage, || {
        insert("commit-a", "commit")?;
        insert("commit-b", "commit")?;
        Ok("body returned Ok")
    });
    let commit_rows = count(&sql, "probe", "commit");

    // 2. An error returned by the body rolls back what it wrote.
    let rollback = transaction(storage, || -> std::result::Result<(), String> {
        insert("rollback-a", "rollback")?;
        insert("rollback-b", "rollback")?;
        Err("the command refused (synthetic)".into())
    });
    let rollback_rows = count(&sql, "probe", "rollback");

    // 3. A failed statement in the middle, propagated with `?`, rolls back the
    //    statements before it, and the ones after it never run.
    let failed_mid = transaction(storage, || {
        insert("mid-a", "mid")?;
        insert("commit-a", "mid")?; // duplicate primary key: fails
        insert("mid-b", "mid")?;
        Ok(())
    });
    let failed_mid_rows = count(&sql, "probe", "mid");

    // 4. A failed statement in the middle that the body handles: the
    //    statements around it commit, the failed one leaves nothing.
    let handled_mid = transaction(storage, || {
        insert("handled-a", "handled")?;
        let refused = insert("commit-b", "handled").err();
        insert("handled-b", "handled")?;
        Ok(refused)
    });
    let handled_mid_rows = count(&sql, "probe", "handled");

    // 5. DDL rolls back too (a migration is one transaction).
    let ddl = transaction(storage, || -> std::result::Result<(), String> {
        run(&sql, "CREATE TABLE ddl_rolled_back (id INTEGER PRIMARY KEY)", &[])?;
        run(&sql, "ALTER TABLE probe ADD COLUMN ddl_extra TEXT", &[])?;
        Err("migration failed (synthetic)".into())
    });
    let ddl_table_left = run(
        &sql,
        "SELECT count(*) FROM sqlite_master WHERE name = 'ddl_rolled_back'",
        &[],
    );
    let ddl_column_left = run(
        &sql,
        "SELECT count(*) FROM pragma_table_info('probe') WHERE name = 'ddl_extra'",
        &[],
    );

    // 6. Nested transactionSync: the inner one fails and is handled.
    let nested = transaction(storage, || {
        insert("nested-outer-a", "nested")?;
        let inner = transaction(storage, || -> std::result::Result<(), String> {
            insert("nested-inner", "nested")?;
            Err("inner refused (synthetic)".into())
        });
        insert("nested-outer-b", "nested")?;
        Ok(inner.err())
    });
    let nested_rows = run(&sql, "SELECT id FROM probe WHERE tag = 'nested' ORDER BY id", &[]);

    // 7. Foreign keys: enforced, and deferrable inside a transaction the way
    //    organization.rs renames a Tag key (PRAGMA defer_foreign_keys).
    let fk_setting = run(&sql, "PRAGMA foreign_keys", &[]);
    let fk_seed = run(
        &sql,
        "INSERT OR IGNORE INTO fk_parent (name, tag) VALUES ('old-key', 'fk')",
        &[],
    )
    .and_then(|_| {
        run(
            &sql,
            "INSERT OR IGNORE INTO fk_child (id, tag, parent_name) VALUES ('c1', 'fk', 'old-key')",
            &[],
        )
    });
    let fk_enforced = run(
        &sql,
        "INSERT INTO fk_child (id, tag, parent_name) VALUES ('orphan', 'fk', 'missing')",
        &[],
    );
    let fk_deferred = transaction(storage, || {
        run(&sql, "PRAGMA defer_foreign_keys = 1", &[])?;
        run(&sql, "UPDATE fk_child SET parent_name = 'new-key' WHERE parent_name = 'old-key'", &[])?;
        run(&sql, "UPDATE fk_parent SET name = 'new-key' WHERE name = 'old-key'", &[])?;
        Ok(())
    });
    let fk_after = run(
        &sql,
        "SELECT (SELECT parent_name FROM fk_child WHERE id = 'c1'), (SELECT group_concat(name) FROM fk_parent)",
        &[],
    );
    // A deferred violation caught before commit with PRAGMA foreign_key_check:
    // the body refuses, so transactionSync rolls back and the object survives.
    let fk_checked_violation = transaction(storage, || {
        run(&sql, "PRAGMA defer_foreign_keys = 1", &[])?;
        run(&sql, "UPDATE fk_child SET parent_name = 'nowhere' WHERE id = 'c1'", &[])?;
        let problems = run(&sql, "PRAGMA foreign_key_check", &[])?;
        if problems.is_empty() { Ok(()) } else { Err(format!("foreign_key_check: {problems:?}")) }
    });
    let fk_after_violation = run(&sql, "SELECT parent_name FROM fk_child WHERE id = 'c1'", &[]);

    // 8. Large integers keep their value through JavaScript numbers.
    let integers = run(
        &sql,
        "SELECT ?, ? + 1, 9007199254740991",
        &[json!(1_765_281_600_000_i64), json!(4_503_599_627_370_495_i64)],
    );

    json!({
        "setup": format!("{setup:?} / {parent:?}"),
        "1_commit": { "expect": "Ok, 2 rows", "result": format!("{commit:?}"), "rows": commit_rows },
        "2_body_error_rolls_back": { "expect": "Err, 0 rows", "result": format!("{rollback:?}"), "rows": rollback_rows },
        "3_failed_statement_propagated": { "expect": "Err (UNIQUE), 0 rows", "result": format!("{failed_mid:?}"), "rows": failed_mid_rows },
        "4_failed_statement_handled": { "expect": "Ok(Some(UNIQUE error)), 2 rows", "result": format!("{handled_mid:?}"), "rows": handled_mid_rows },
        "5_ddl_rolls_back": { "expect": "Err, table 0, column 0", "result": format!("{ddl:?}"), "table_left": format!("{ddl_table_left:?}"), "column_left": format!("{ddl_column_left:?}") },
        "6_nested": { "expect": "documented by observation", "result": format!("{nested:?}"), "rows": format!("{nested_rows:?}") },
        "7_foreign_keys": {
            "pragma_foreign_keys": format!("{fk_setting:?}"),
            "seed": format!("{fk_seed:?}"),
            "orphan_insert_expect_err": format!("{fk_enforced:?}"),
            "deferred_rename_expect_ok": format!("{fk_deferred:?}"),
            "after_rename_expect_new-key,new-key": format!("{fk_after:?}"),
            "deferred_violation_checked_expect_err": format!("{fk_checked_violation:?}"),
            "after_violation_expect_new-key": format!("{fk_after_violation:?}"),
        },
        "8_integers": format!("{integers:?}"),
    })
}

/// A deferred foreign-key violation left in place when the body returns Ok.
/// Run on its own object: the first run reset the whole Durable Object.
fn deferred_violation_probe(storage: &Storage) -> Value {
    let sql = storage.sql();
    let setup = run(&sql, "CREATE TABLE IF NOT EXISTS fk_parent (name TEXT PRIMARY KEY NOT NULL, tag TEXT NOT NULL)", &[])
        .and_then(|_| run(&sql, "CREATE TABLE IF NOT EXISTS fk_child (id TEXT PRIMARY KEY NOT NULL, tag TEXT NOT NULL,
               parent_name TEXT NOT NULL REFERENCES fk_parent(name))", &[]))
        .and_then(|_| run(&sql, "INSERT OR IGNORE INTO fk_parent (name, tag) VALUES ('k', 'fk')", &[]))
        .and_then(|_| run(&sql, "INSERT OR IGNORE INTO fk_child (id, tag, parent_name) VALUES ('c1', 'fk', 'k')", &[]));
    let result = transaction(storage, || {
        run(&sql, "PRAGMA defer_foreign_keys = 1", &[])?;
        run(&sql, "UPDATE fk_child SET parent_name = 'nowhere' WHERE id = 'c1'", &[])?;
        Ok(())
    });
    let after = run(&sql, "SELECT parent_name FROM fk_child WHERE id = 'c1'", &[]);
    json!({ "setup": format!("{setup:?}"), "transaction": format!("{result:?}"), "after_in_same_request": format!("{after:?}") })
}

/// How a Rust integer reaches SQLite: workers-rs turns `Integer` into a JS
/// number; a JS BigInt is the other candidate.
fn bind_probe(storage: &Storage) -> Value {
    let sql = storage.sql();
    let shapes: Vec<(&str, JsValue)> = vec![
        ("SqlStorageValue::Integer(7) (JS number)", SqlStorageValue::Integer(7).into()),
        ("JS BigInt 7n", JsValue::from(7_i64)),
        ("JS BigInt 2^53 + 1", JsValue::from(9_007_199_254_740_993_i64)),
        ("JS number 7.5", JsValue::from(7.5_f64)),
        ("JS true", JsValue::TRUE),
    ];
    let mut out = Vec::new();
    for (label, value) in shapes {
        let result = sql
            .exec_raw("SELECT typeof(?1), ?1 || '', ?1 / 2", vec![value])
            .and_then(|cursor| {
                cursor
                    .raw()
                    .map(|row| row.map(|r| r.into_iter().map(from_sql_value).collect::<Vec<_>>()))
                    .collect::<Result<Vec<_>>>()
            })
            .map_err(|e| e.to_string());
        out.push(json!({ "bound": label, "typeof, as text, /2": format!("{result:?}") }));
    }
    let cast = run(&sql, "SELECT typeof(CAST(?1 AS INTEGER)), CAST(?1 AS INTEGER) / 2", &[json!(7)]);
    out.push(json!({ "bound": "JS number 7 with CAST(?1 AS INTEGER) in SQL", "typeof, /2": format!("{cast:?}") }));
    json!(out)
}

/// A Rust panic inside the transaction body. Run last: it may poison the
/// wasm instance, which the next request then reveals.
fn panic_probe(storage: &Storage) -> Value {
    let sql = storage.sql();
    let _ = run(&sql, "CREATE TABLE IF NOT EXISTS probe (id TEXT PRIMARY KEY NOT NULL, tag TEXT NOT NULL)", &[]);
    let result = transaction(storage, || -> std::result::Result<(), String> {
        run(&sql, "INSERT INTO probe (id, tag) VALUES ('panic-a', 'panic')", &[])?;
        panic!("synthetic panic inside transactionSync");
    });
    json!({ "result": format!("{result:?}") })
}

// ---------------------------------------------------------------------------
// The Durable Object and the Worker.
// ---------------------------------------------------------------------------

#[durable_object]
pub struct Probe {
    state: State,
}

impl DurableObject for Probe {
    fn new(state: State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let path = req.path();
        let op = path.rsplit('/').next().unwrap_or_default().to_string();
        let storage = self.state.storage();
        match op.as_str() {
            "tx" => Response::from_json(&transaction_probe(&storage)),
            "panic" => Response::from_json(&panic_probe(&storage)),
            "fkdeferred" => Response::from_json(&deferred_violation_probe(&storage)),
            "fkstate" => {
                let rows = run(&storage.sql(), "SELECT id, parent_name FROM fk_child", &[]);
                Response::from_json(&json!({ "rows": format!("{rows:?}") }))
            }
            "count" => {
                let rows = run(&storage.sql(), "SELECT tag, count(*) FROM probe GROUP BY tag ORDER BY tag", &[]);
                Response::from_json(&json!({ "rows": format!("{rows:?}") }))
            }
            "exec" => {
                let request: ExecRequest = req.json().await?;
                let sql = storage.sql();
                if request.in_transaction {
                    let mut results = Vec::new();
                    let outcome = transaction(&storage, || {
                        results = exec_all(&sql, &request);
                        match results.iter().position(|r| !r.ok) {
                            Some(i) => Err(format!("statement {i} failed")),
                            None => Ok(()),
                        }
                    });
                    Response::from_json(&json!({ "transaction": format!("{outcome:?}"), "results": results }))
                } else {
                    Response::from_json(&json!({ "results": exec_all(&sql, &request) }))
                }
            }
            "bind" => Response::from_json(&bind_probe(&storage)),
            "size" => Response::from_json(&json!({ "database_size": storage.sql().database_size() })),
            _ => Response::error("unknown probe", 404),
        }
    }
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    // A throwaway probe that runs arbitrary SQL: refuse anyone without the
    // token set with `wrangler secret put SPIKE_TOKEN` (or .dev.vars locally).
    let token = env.secret("SPIKE_TOKEN").map(|s| s.to_string()).unwrap_or_default();
    let given = req.headers().get("x-spike-token")?.unwrap_or_default();
    if token.is_empty() || given != token {
        return Response::error("forbidden", 403);
    }
    // /do/<object name>/<probe>
    let path = req.path();
    let mut parts = path.trim_start_matches('/').split('/');
    match (parts.next(), parts.next()) {
        (Some("do"), Some(name)) if !name.is_empty() => {
            let stub = env.durable_object("PROBE")?.get_by_name(name)?;
            stub.fetch_with_request(req).await
        }
        _ => Response::error("use /do/<name>/<probe>", 404),
    }
}
