//! The storage seam's own rules (ADR 0015, Ticket 01 Step 0), checked on a
//! file and inside a Durable Object alike. Synthetic data only.

mod support;
use support::*;

use tasknotes_core::db::ErrorCode;
use tasknotes_core::tasks::CreateTask;

fn tag_rows(db: &TestDb, tag: &str) -> i64 {
    sql(db)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM task_tags WHERE tag_name = ?1",
            params![tag],
            |row| row.get(0),
        )
        .unwrap()
}

/// Rule 1: a Durable Object does not check deferred keys when it commits,
/// so the seam checks them itself, and a broken one undoes the whole write.
#[test]
fn a_write_that_leaves_a_deferred_key_broken_is_refused_and_undone() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let task = store
        .create_task(CreateTask {
            title: "Synthetic".into(),
            description: String::new(),
        })
        .unwrap();
    let conn = sql(&db).unwrap();
    conn.enable_foreign_keys().unwrap();

    let refused = conn
        .write_transaction(|tx| {
            tx.defer_foreign_keys()?;
            tx.execute(
                "INSERT INTO task_tags (task_id, tag_name) VALUES (?1, 'nowhere')",
                params![task.id],
            )?;
            Ok::<_, SqlError>(())
        })
        .unwrap_err();
    assert_eq!(refused.code(), Some(ErrorCode::Constraint), "{refused:?}");
    assert_eq!(tag_rows(&db, "nowhere"), 0);

    // The same write with its parent row in place commits.
    conn.write_transaction(|tx| {
        tx.defer_foreign_keys()?;
        tx.execute(
            "INSERT INTO task_tags (task_id, tag_name) VALUES (?1, 'kept')",
            params![task.id],
        )?;
        tx.execute(
            "INSERT INTO tags (name, fold) VALUES ('kept', 'kept')",
            params![],
        )?;
        Ok::<_, SqlError>(())
    })
    .unwrap();
    assert_eq!(tag_rows(&db, "kept"), 1);
}
