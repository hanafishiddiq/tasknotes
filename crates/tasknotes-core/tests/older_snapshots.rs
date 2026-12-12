//! Batch 6, Ticket 08 (ADR 0020, "Not yet", review 2026-12-11): a
//! Snapshot taken under an older schema loads through the same migrations a
//! file Backup gets, so every kept Snapshot stays restorable after a schema
//! change.
//!
//! `fixtures/snapshot-v33.json` was taken by the schema v33 core itself
//! (commit b62462e, the last before v34) from a synthetic database: two
//! Lists, three Tasks (one removed by an approved Bulk Change), tags,
//! Progress, a Subtask, an image, a Note Folder, a linked Note and a Note
//! excluded from AI. Its `images` holds the image's bytes for the Worker's
//! tests. Synthetic data only.

#![cfg(not(target_arch = "wasm32"))]

mod support;
use support::*;

use serde_json::Value;
use tasknotes_core::audit::AuditAction;
use tasknotes_core::bulk::BulkRequestStatus;
use tasknotes_core::privacy::SetNoteExcludeFromAi;
use tasknotes_core::snapshot::{OLDEST_SNAPSHOT_SCHEMA, Snapshot};
use tasknotes_core::tasks::{SCHEMA_VERSION, TaskError, TaskStore, UpdateTask};

const FIXTURE: &str = include_str!("fixtures/snapshot-v33.json");

fn v33() -> Snapshot {
    let mut fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    serde_json::from_value(fixture["snapshot"].take()).unwrap()
}

fn rows<'a>(snapshot: &'a Snapshot, table: &str) -> &'a [Value] {
    &snapshot
        .tables
        .iter()
        .find(|t| t.name == table)
        .unwrap_or_else(|| panic!("no {table}"))
        .rows
}

fn task_titled(store: &TaskStore, title: &str) -> tasknotes_core::tasks::Task {
    store
        .list_tasks(100, None)
        .unwrap()
        .items
        .into_iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("no Task {title}"))
}

#[test]
fn the_fixture_comes_from_the_previous_schema() {
    let old = v33();
    assert_eq!(old.schema_version, 33);
    assert!(old.schema_version < SCHEMA_VERSION);
    assert_eq!(OLDEST_SNAPSHOT_SCHEMA, 33, "Snapshots began at v33");
    // v34 gave Audit Entries the Agent Key: the fixture has none.
    assert!(
        rows(&old, "audit_entries")
            .iter()
            .all(|r| r.get("agent_key").is_none())
    );
}

#[test]
fn an_older_snapshot_is_brought_forward_through_the_migrations() {
    let old = v33();
    let current = old.brought_forward().unwrap();
    assert_eq!(current.schema_version, SCHEMA_VERSION);
    assert_eq!(current.taken_at, old.taken_at, "it is still that moment");
    assert_eq!(current.images, old.images);
    // v35 added the field clocks (Ticket 07), empty: nothing was edited
    // since by anyone the clock rule would meet.
    let mut names: Vec<&str> = old.tables.iter().map(|t| t.name.as_str()).collect();
    names.push("field_clocks");
    assert_eq!(
        current
            .tables
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        names
    );
    assert!(current.tables.last().unwrap().rows.is_empty());
    // Every row arrives; v34's column is added empty, as on a file.
    for (before, after) in old.tables.iter().zip(&current.tables) {
        assert_eq!(after.rows.len(), before.rows.len(), "{}", before.name);
        for (b, a) in before.rows.iter().zip(&after.rows) {
            let mut expected = b.clone();
            if before.name == "audit_entries" {
                expected["agent_key"] = Value::Null;
            }
            assert_eq!(a, &expected, "{}", before.name);
        }
    }
    // A current one is already there.
    assert_eq!(current.brought_forward().unwrap(), current);
}

#[test]
fn an_older_snapshot_loads_into_an_empty_account() {
    let db = TestDb::new();
    let account = open(&db).unwrap();
    // As it was taken, the current schema refuses it.
    assert!(matches!(
        account.load_snapshot_into_empty(&v33()),
        Err(TaskError::SnapshotNotUsable)
    ));
    let current = v33().brought_forward().unwrap();
    account.load_snapshot_into_empty(&current).unwrap();
    let shelf = task_titled(&account, "Synthetic shelf");
    assert_eq!(shelf.progress, 40);
    assert_eq!(account.take_snapshot().unwrap().tables, current.tables);
}

#[test]
fn an_older_snapshot_restores_an_account_under_the_restore_rules() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let old = v33();
    store
        .load_snapshot_into_empty(&old.brought_forward().unwrap())
        .unwrap();
    // After the Snapshot: a rename, and the shared Note made private.
    let plan = rows(&old, "notes")
        .iter()
        .find(|n| n["exclude_from_ai"] == 0)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    store
        .set_note_exclude_from_ai(SetNoteExcludeFromAi {
            id: plan.clone(),
            exclude_from_ai: true,
        })
        .unwrap();
    let shelf = task_titled(&store, "Synthetic shelf");
    let renamed = store
        .update_task(UpdateTask {
            id: shelf.id.clone(),
            title: "Synthetic renamed".into(),
            description: shelf.description.clone(),
            expected_revision: shelf.revision,
        })
        .unwrap();
    let before = store.list_audit_entries(None, 100, None).unwrap().items;

    assert!(matches!(
        store.check_restorable(&old),
        Err(TaskError::SnapshotNotUsable)
    ));
    let current = old.brought_forward().unwrap();
    store.check_restorable(&current).unwrap();
    store.restore_snapshot(&current, "manual-v33").unwrap();

    let back = store.get_task(&shelf.id).unwrap().unwrap();
    assert_eq!(back.title, "Synthetic shelf");
    assert!(back.revision > renamed.revision, "a new revision");
    let after = store.list_audit_entries(None, 100, None).unwrap().items;
    let (restore, carried) = after.split_first().unwrap();
    assert_eq!(restore.action, AuditAction::BackupRestore);
    assert_eq!(restore.entity_id, "manual-v33");
    assert_eq!(carried, before.as_slice(), "Audit Entries since are kept");
    let bulk = rows(&current, "bulk_requests")[0]["id"].as_str().unwrap();
    assert_eq!(
        store.bulk_request(bulk).unwrap().status,
        BulkRequestStatus::Applied
    );
    let diary = rows(&current, "notes")
        .iter()
        .find(|n| n["exclude_from_ai"] == 1)
        .unwrap()["id"]
        .as_str()
        .unwrap();
    assert!(store.get_note(diary).unwrap().unwrap().exclude_from_ai);
    assert!(
        store.get_note(&plan).unwrap().unwrap().exclude_from_ai,
        "a Note made private since stays private"
    );
    assert_eq!(task_titled(&store, "Synthetic inbox").progress, 0);
}

#[test]
fn an_older_snapshot_holding_its_tables_in_another_order_is_still_brought_forward() {
    let mut shuffled = v33();
    shuffled.tables.reverse();
    let current = shuffled.brought_forward().unwrap();
    assert_eq!(current, v33().brought_forward().unwrap());
}

#[test]
fn a_snapshot_no_schema_this_core_knows_is_refused() {
    let old = v33();
    let newer = Snapshot {
        schema_version: SCHEMA_VERSION + 1,
        ..old.clone()
    };
    assert!(matches!(
        newer.brought_forward(),
        Err(TaskError::SnapshotNotUsable)
    ));
    let before_snapshots = Snapshot {
        schema_version: OLDEST_SNAPSHOT_SCHEMA - 1,
        ..old.clone()
    };
    assert!(matches!(
        before_snapshots.brought_forward(),
        Err(TaskError::SnapshotNotUsable)
    ));
    let mut foreign = old.clone();
    foreign.format = "something-else".into();
    assert!(matches!(
        foreign.brought_forward(),
        Err(TaskError::SnapshotNotUsable)
    ));
    // A row that does not fit its schema's table.
    let mut misfit = old.clone();
    let tasks = misfit
        .tables
        .iter_mut()
        .find(|t| t.name == "tasks")
        .unwrap();
    tasks.rows[0]["agent_key"] = Value::Null;
    assert!(matches!(
        misfit.brought_forward(),
        Err(TaskError::SnapshotNotUsable)
    ));
    // Only the tables a Snapshot held under its schema, each once.
    let mut stranger = old.clone();
    stranger.tables[0].name = "account_settings".into();
    let mut short = old.clone();
    short.tables.pop();
    let mut twice = old.clone();
    twice.tables.push(old.tables[0].clone());
    for wrong in [stranger, short, twice] {
        assert!(matches!(
            wrong.brought_forward(),
            Err(TaskError::SnapshotNotUsable)
        ));
    }
    // A broken link between rows is refused too, not loaded half.
    let mut broken = old;
    let links = broken
        .tables
        .iter_mut()
        .find(|t| t.name == "task_note_links")
        .unwrap();
    links.rows[0]["task_id"] = "nowhere".into();
    assert!(broken.brought_forward().is_err());
}
