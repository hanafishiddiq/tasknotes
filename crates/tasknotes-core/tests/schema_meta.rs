//! Batch 6, Ticket 01 (ADR 0015): from v29 the schema version lives in a
//! `schema_meta` table, because a Durable Object refuses
//! `PRAGMA user_version`; v30 adds the change feed (ADR 0016); v31 the
//! Account's settings with its time zone; v32 gives each image its size and
//! SHA-256 (ADR 0020). None changes a row of the user's data. Synthetic data
//! only.

// Native only: these upgrade files of older versions; an Account's database is created at the current schema.
#![cfg(not(target_arch = "wasm32"))]

mod support;
use support::BEFORE_V29;

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Connection;
use tasknotes_core::calendar::TimeZone;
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
    assert_eq!(SCHEMA_VERSION, 32);
    assert_eq!(versions(&db), (32, Some(32)));
}

fn synthetic_database(db: &Path) {
    let store = TaskStore::open(db).unwrap();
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

/// Upgrades the file and checks that every table it had keeps every row,
/// that the feed's own tables start empty but for its one state row, and
/// that the settings start on this computer's zone.
fn upgrades_without_changing_any_row(db: &Path, from: i64) {
    let before = every_row(db);
    TaskStore::open(db).unwrap();
    assert_eq!(versions(db), (SCHEMA_VERSION, Some(SCHEMA_VERSION)));
    let mut after = every_row(db);
    for (table, rows) in &before {
        assert_eq!(
            after.remove(table).as_ref(),
            Some(rows),
            "{table} changed (from v{from})"
        );
    }
    let added: Vec<&str> = after.keys().map(String::as_str).collect();
    let mut expected = vec!["account_settings"];
    if from < 30 {
        expected.extend([
            "change_feed",
            "command_results",
            "feed_capture",
            "feed_state",
        ]);
    }
    expected.sort();
    assert_eq!(added, expected, "from v{from}");
    let zone = TimeZone::system_name().unwrap_or_else(|| "UTC".into());
    let settings = &after["account_settings"];
    assert_eq!(settings.len(), 1);
    assert!(
        settings[0].starts_with(&format!(
            "Integer(1)|Text({:?})|Integer(1)|",
            zone.as_bytes()
        )),
        "{settings:?}"
    );
    if from >= 30 {
        return;
    }
    assert_eq!(
        after["feed_state"],
        ["Integer(1)|Integer(0)|Integer(0)|Integer(0)|Integer(0)"]
    );
    assert!(after["change_feed"].is_empty() && after["command_results"].is_empty());
}

#[test]
fn a_v28_database_upgrades_without_changing_any_row() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("v28.db");
    synthetic_database(&db);
    // As v28 left it: no `schema_meta`, no feed, the version in `user_version`.
    Connection::open(&db)
        .unwrap()
        .execute_batch(&format!("{BEFORE_V29} PRAGMA user_version = 28;"))
        .unwrap();
    assert_eq!(versions(&db), (28, None));
    upgrades_without_changing_any_row(&db, 28);
}

#[test]
fn a_v29_database_gains_an_empty_feed_and_keeps_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("v29.db");
    synthetic_database(&db);
    // As v29 left it: `schema_meta` at 29, no feed.
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(&format!(
        "{BEFORE_V29} {} INSERT INTO schema_meta (id, version) VALUES (1, 29);
         PRAGMA user_version = 29;",
        tasknotes_core::db::SCHEMA_META_SQL.to_string() + ";"
    ))
    .unwrap();
    drop(conn);
    assert_eq!(versions(&db), (29, Some(29)));
    upgrades_without_changing_any_row(&db, 29);
}

#[test]
fn a_v30_database_gains_the_accounts_settings_and_feeds_them() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("v30.db");
    synthetic_database(&db);
    // As v30 left it: everything but the settings.
    Connection::open(&db)
        .unwrap()
        .execute_batch(
            "DROP TABLE account_settings;
             UPDATE schema_meta SET version = 30;
             PRAGMA user_version = 30;",
        )
        .unwrap();
    assert_eq!(versions(&db), (30, Some(30)));
    upgrades_without_changing_any_row(&db, 30);
    // The upgraded table is fed like any other.
    let store = TaskStore::open(&db).unwrap();
    let outcome = store
        .run_command(tasknotes_core::commands::Envelope {
            command: "set_time_zone".into(),
            args: serde_json::json!({"timeZone": "Asia/Jakarta", "expectedRevision": 1}),
            read_revision: 0,
            client_change_id: "tz-upgrade".into(),
        })
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    let fed: i64 = Connection::open(&db)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM change_feed WHERE rows LIKE '%account_settings%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fed, 1);
}

#[test]
fn a_v31_database_keeps_its_images_and_gains_their_size_and_digest() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("v31.db");
    let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    let image = {
        let store = TaskStore::open(&db).unwrap();
        let task = store
            .create_task(CreateTask {
                title: "Synthetic shelf".into(),
                description: String::new(),
            })
            .unwrap();
        store
            .add_task_image(tasknotes_core::task_images::AddTaskImage {
                task_id: task.id,
                media_type: "image/png".into(),
                bytes: png.to_vec(),
            })
            .unwrap()
    };
    // As v31 left it: bytes required, no size, no digest.
    Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TABLE old_images (
                 id TEXT PRIMARY KEY NOT NULL,
                 task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE RESTRICT,
                 media_type TEXT NOT NULL,
                 bytes BLOB NOT NULL CHECK(length(bytes) BETWEEN 1 AND 10485760),
                 created_at INTEGER NOT NULL
             );
             INSERT INTO old_images SELECT id, task_id, media_type, bytes, created_at
               FROM task_images;
             DROP TABLE task_images;
             ALTER TABLE old_images RENAME TO task_images;
             CREATE INDEX task_images_task ON task_images(task_id, created_at);
             UPDATE schema_meta SET version = 31;
             PRAGMA user_version = 31;",
        )
        .unwrap();
    assert_eq!(versions(&db), (31, Some(31)));
    let before = every_row(&db);
    let store = TaskStore::open(&db).unwrap();
    assert_eq!(versions(&db), (32, Some(32)));
    let (kept, bytes) = store.read_task_image(&image.id).unwrap();
    assert_eq!(bytes, png);
    assert_eq!(kept, image);
    // Every other table is as it was, and the rebuilt one is fed again.
    let mut after = every_row(&db);
    after.remove("task_images");
    let mut before = before;
    before.remove("task_images");
    assert_eq!(before, after);
    let coverage = store.feed_coverage().unwrap();
    assert!(coverage.missing_triggers.is_empty(), "{coverage:?}");
}

#[test]
fn before_v29_takes_out_everything_v29_and_v30_added() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    TaskStore::open(&db).unwrap();
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(BEFORE_V29).unwrap();
    let left: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE name = 'schema_meta'
             OR name LIKE 'feed%'
             OR name IN ('change_feed', 'command_results', 'account_settings')",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_newer_schema_meta_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("newer.db");
    TaskStore::open(&db).unwrap();
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute("UPDATE schema_meta SET version = ?1", [SCHEMA_VERSION + 1])
            .unwrap();
    }
    assert!(matches!(
        TaskStore::open(&db),
        Err(tasknotes_core::tasks::TaskError::UnsupportedSchema(v)) if v == SCHEMA_VERSION + 1
    ));
}

/// A file is as new as the newest version it records: one whose
/// `user_version` alone is newer (as an older Tasknotes would read it) is
/// refused too, and left as it was.
#[test]
fn a_newer_user_version_is_refused_and_left_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("newer.db");
    TaskStore::open(&db).unwrap();
    Connection::open(&db)
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    assert!(matches!(
        TaskStore::open(&db),
        Err(tasknotes_core::tasks::TaskError::UnsupportedSchema(99))
    ));
    assert_eq!(versions(&db), (99, Some(SCHEMA_VERSION)));
}
