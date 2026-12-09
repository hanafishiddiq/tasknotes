//! Batch 6, Ticket 01 (ADR 0015): from v29 the schema version lives in a
//! `schema_meta` table, because a Durable Object refuses
//! `PRAGMA user_version`. Synthetic data only.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Connection;
use tasknotes_core::notes::CreateNote;
use tasknotes_core::tasks::{CreateList, CreateTask, SCHEMA_VERSION, TaskStore};

/// Every row of every table but `schema_meta`, as text, sorted.
fn every_row(db: &Path) -> BTreeMap<String, Vec<String>> {
    let conn = Connection::open(db).unwrap();
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table'
             AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' AND name <> 'schema_meta'",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    tables
        .into_iter()
        .map(|table| {
            let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = stmt.column_count();
            let mut rows: Vec<String> = stmt
                .query_map([], |row| {
                    Ok((0..columns)
                        .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            rows.sort();
            (table, rows)
        })
        .collect()
}

fn versions(db: &Path) -> (i64, Option<i64>) {
    let conn = Connection::open(db).unwrap();
    let user_version = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    let meta = conn
        .query_row("SELECT version FROM schema_meta WHERE id = 1", [], |r| {
            r.get(0)
        })
        .ok();
    (user_version, meta)
}

#[test]
fn a_new_database_keeps_its_version_in_schema_meta_and_user_version() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("new.db");
    TaskStore::open(&db).unwrap();
    assert_eq!(SCHEMA_VERSION, 29);
    assert_eq!(versions(&db), (29, Some(29)));
}

#[test]
fn a_v28_database_upgrades_without_changing_any_row() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("v28.db");
    {
        let store = TaskStore::open(&db).unwrap();
        let list = store
            .create_list(CreateList {
                name: "Synthetic".into(),
            })
            .unwrap();
        for i in 0..3 {
            store
                .create_task_in_list(
                    CreateTask {
                        title: format!("Synthetic task {i}"),
                        description: "Synthetic".into(),
                    },
                    Some(list.id.as_str()),
                )
                .unwrap();
        }
        store
            .create_note(CreateNote {
                markdown: "# Synthetic note\n\ncafé".into(),
                folder_id: None,
            })
            .unwrap();
    }
    // As v28 left it: no `schema_meta`, the version in `user_version`.
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("DROP TABLE schema_meta; PRAGMA user_version = 28;")
            .unwrap();
    }
    let before = every_row(&db);
    assert_eq!(versions(&db), (28, None));

    TaskStore::open(&db).unwrap();

    assert_eq!(versions(&db), (29, Some(29)));
    assert_eq!(every_row(&db), before, "the upgrade changed no row");
}

#[test]
fn a_newer_schema_meta_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("newer.db");
    TaskStore::open(&db).unwrap();
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute("UPDATE schema_meta SET version = 30", [])
            .unwrap();
    }
    assert!(matches!(
        TaskStore::open(&db),
        Err(tasknotes_core::tasks::TaskError::UnsupportedSchema(30))
    ));
}
