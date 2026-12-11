//! Batch 6, Ticket 01 (ADR 0020): a Snapshot is a consistent dump of one
//! database's rows (image bytes stay in R2) plus the list of its images. It
//! loads into an empty Account byte for byte, revisions kept, which is how
//! the pre-Account data moves in; or it restores an Account under the
//! glossary's Restore rules. Retention is the Backups' 7/4/3, 10 Manual,
//! Pre-restore never pruned. Synthetic data only.

mod support;
use support::*;

use tasknotes_core::audit::{AuditAction, AuditEntry};
use tasknotes_core::bulk::{BulkAction, BulkRequestStatus};
use tasknotes_core::calendar::TimeZone;
use tasknotes_core::commands::{Envelope, FeedRead};
use tasknotes_core::notes::CreateNote;
use tasknotes_core::privacy::SetNoteExcludeFromAi;
use tasknotes_core::snapshot::{Snapshot, SnapshotEntry, SnapshotKind, daily_due, to_prune};
use tasknotes_core::subtasks::AddSubtask;
use tasknotes_core::task_images::AddTaskImage;
use tasknotes_core::tasks::{
    CreateList, CreateTask, RecordProgress, Task, TaskError, TaskStore, UpdateTask,
};
use tasknotes_core::tasks::{CreateSubList, PatchTaskDetails};

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
const DAY: i64 = 86_400_000;

fn task(store: &TaskStore, title: &str, list: Option<&str>) -> Task {
    store
        .create_task_in_list(
            CreateTask {
                title: title.into(),
                description: "Synthetic notes, café".into(),
            },
            list,
        )
        .unwrap()
}

/// A little of everything a database holds.
fn world(store: &TaskStore) -> Task {
    let top = store
        .create_list(CreateList {
            name: "Synthetic top".into(),
        })
        .unwrap();
    let inner = store
        .create_sub_list(CreateSubList {
            name: "Synthetic inner".into(),
            parent_id: top.id.clone(),
        })
        .unwrap();
    let shelf = task(store, "Synthetic shelf", Some(&inner.id));
    let shelf = store
        .patch_task_details(PatchTaskDetails {
            id: shelf.id.clone(),
            expected_revision: shelf.revision,
            tags: Some(vec!["home".into(), "Wood".into()]),
            due_date: None,
        })
        .unwrap();
    let shelf = store
        .record_progress(RecordProgress {
            id: shelf.id.clone(),
            expected_revision: shelf.revision,
            status: None,
            progress: Some(40),
            next_step: None,
            note: Some("Synthetic progress".into()),
        })
        .unwrap();
    store
        .add_subtask(AddSubtask {
            task_id: shelf.id.clone(),
            text: "Synthetic screws".into(),
        })
        .unwrap();
    store
        .add_task_image(AddTaskImage {
            task_id: shelf.id.clone(),
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        })
        .unwrap();
    let note = store
        .create_note(CreateNote {
            markdown: "# Synthetic plan\n\nMeasure twice".into(),
            folder_id: None,
        })
        .unwrap();
    store.link_note(&shelf.id, &note.id).unwrap();
    task(store, "Synthetic inbox", None);
    store.get_task(&shelf.id).unwrap().unwrap()
}

fn audit(store: &TaskStore) -> Vec<AuditEntry> {
    store.list_audit_entries(None, 100, None).unwrap().items
}

fn rename(store: &TaskStore, task: &Task, title: &str) -> Result<Task, TaskError> {
    store.update_task(UpdateTask {
        id: task.id.clone(),
        title: title.into(),
        description: task.description.clone(),
        expected_revision: task.revision,
    })
}

// Native only: two databases in one test; the Worker's tests move a Snapshot between two Durable Objects.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_snapshot_loads_into_an_empty_account_byte_for_byte() {
    let from = TestDb::new();
    let store = open(&from).unwrap();
    world(&store);
    let snapshot = store.take_snapshot().unwrap();
    assert_eq!(snapshot.images.len(), 1);
    assert!(snapshot.tables.iter().all(|t| t.name != "account_settings"));

    // Through JSON, as it travels to R2 and back.
    let travelled: Snapshot =
        serde_json::from_slice(&serde_json::to_vec(&snapshot).unwrap()).unwrap();
    let into = TestDb::new();
    let account = open(&into).unwrap();
    account.load_snapshot_into_empty(&travelled).unwrap();
    let copied = account.take_snapshot().unwrap();
    assert_eq!(
        copied.tables, snapshot.tables,
        "every row, revision and entry"
    );
    assert_eq!(copied.images, snapshot.images);
    // Search tables are rebuilt by the rows' own triggers.
    let found = account
        .query_tasks(
            &tasknotes_core::tasks::TaskQuery {
                text: "cafe".into(),
                ..Default::default()
            },
            10,
            None,
        )
        .unwrap();
    assert_eq!(found.items.len(), 2);
    // Copies made before rebuild.
    assert!(matches!(
        account.feed_after(0, 10).unwrap(),
        FeedRead::Resync { .. }
    ));
    // Only into an empty one.
    assert!(matches!(
        account.load_snapshot_into_empty(&travelled),
        Err(TaskError::AccountNotEmpty)
    ));
}

#[test]
fn a_restore_brings_back_the_rows_and_keeps_what_the_glossary_keeps() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let shelf = world(&store);
    let snapshot = store.take_snapshot().unwrap();

    // After the Snapshot: a rename, a refusal, new progress and a Task.
    let renamed = rename(&store, &shelf, "Synthetic renamed").unwrap();
    assert!(rename(&store, &shelf, "Synthetic stale").is_err());
    store
        .record_progress(RecordProgress {
            id: renamed.id.clone(),
            expected_revision: renamed.revision,
            status: None,
            progress: Some(90),
            next_step: None,
            note: None,
        })
        .unwrap();
    task(&store, "Synthetic made later", None);
    let before = audit(&store);

    store.restore_snapshot(&snapshot, "manual-1").unwrap();

    let back = store.get_task(&shelf.id).unwrap().unwrap();
    assert_eq!(back.title, "Synthetic shelf");
    assert_eq!(back.progress, 40);
    // A new revision: a client holding the renamed one cannot overwrite it.
    assert!(back.revision > renamed.revision + 1, "{back:?}");
    assert_eq!(store.list_tasks(10, None).unwrap().items.len(), 2);
    // Every Audit Entry since is kept, after the restore's own.
    let after = audit(&store);
    let (restore, carried) = after.split_first().unwrap();
    assert_eq!(restore.action, AuditAction::BackupRestore);
    assert_eq!(restore.entity_id, "manual-1");
    assert_eq!(carried, before.as_slice());
    assert!(rename(&store, &renamed, "Synthetic too late").is_err());
    // Image bytes kept in the file survive too.
    let image = store.list_task_images().unwrap().remove(0);
    assert_eq!(store.read_task_image(&image.id).unwrap().1, PNG);
    // The append-only rules are back, and no staging table is left.
    let coverage = store.feed_coverage().unwrap();
    assert!(
        coverage.unclassified.is_empty() && coverage.missing_triggers.is_empty(),
        "{coverage:?}"
    );
    assert!(
        sql(&db)
            .unwrap()
            .execute("DELETE FROM audit_entries", params![])
            .is_err()
    );
}

#[test]
fn a_restore_makes_every_copy_rebuild_and_refuses_changes_read_before_it() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let shelf = world(&store);
    let snapshot = store.take_snapshot().unwrap();
    let renamed = store
        .run_command(Envelope {
            command: "update_task".into(),
            args: serde_json::json!({
                "id": shelf.id, "title": "Synthetic renamed",
                "description": shelf.description, "expectedRevision": shelf.revision
            }),
            read_revision: 0,
            client_change_id: "before".into(),
            ..Default::default()
        })
        .unwrap();
    let read = renamed.seq.unwrap();
    store.restore_snapshot(&snapshot, "manual-1").unwrap();
    assert!(matches!(
        store.feed_after(read, 10).unwrap(),
        FeedRead::Resync { .. }
    ));
    let stale = store.run_command(Envelope {
        command: "create_task".into(),
        args: serde_json::json!({"title": "Synthetic late", "description": ""}),
        read_revision: read,
        client_change_id: "after".into(),
        ..Default::default()
    });
    assert!(matches!(stale, Err(TaskError::DatabaseRestored)));
}

#[test]
fn a_note_private_now_stays_private_and_a_decided_bulk_change_stays_decided() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    world(&store);
    let note = store
        .create_note(CreateNote {
            markdown: "# Synthetic diary".into(),
            folder_id: None,
        })
        .unwrap();
    let doomed = task(&store, "Synthetic doomed", None);
    let requested = open_as(&db, Interface::Mcp)
        .unwrap()
        .request_bulk(BulkAction::RemoveTasks, vec![doomed.id.clone()])
        .unwrap()
        .request;
    let snapshot = store.take_snapshot().unwrap();
    store
        .set_note_exclude_from_ai(SetNoteExcludeFromAi {
            id: note.id.clone(),
            exclude_from_ai: true,
        })
        .unwrap();
    store.approve_bulk_request(&requested.id).unwrap();

    store.restore_snapshot(&snapshot, "manual-1").unwrap();

    assert!(store.get_note(&note.id).unwrap().unwrap().exclude_from_ai);
    // A store opened before the restore is refused; a new one is not.
    let ai = open_as(&db, Interface::Mcp).unwrap();
    assert!(ai.get_note(&note.id).unwrap().is_none());
    assert_eq!(
        store.bulk_request(&requested.id).unwrap().status,
        BulkRequestStatus::Applied
    );
}

#[test]
fn only_the_person_takes_or_restores_a_snapshot_of_this_schema() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    world(&store);
    let snapshot = store.take_snapshot().unwrap();
    let ai = open_as(&db, Interface::Mcp).unwrap();
    assert!(matches!(ai.take_snapshot(), Err(TaskError::DesktopOnly)));
    assert!(matches!(
        ai.restore_snapshot(&snapshot, "manual-1"),
        Err(TaskError::RestoreNotAllowed)
    ));
    let mut older = snapshot.clone();
    older.schema_version -= 1;
    assert!(matches!(
        store.restore_snapshot(&older, "manual-1"),
        Err(TaskError::SnapshotNotUsable)
    ));
    let mut foreign = snapshot.clone();
    foreign.format = "something-else".into();
    assert!(matches!(
        store.restore_snapshot(&foreign, "manual-1"),
        Err(TaskError::SnapshotNotUsable)
    ));
}

#[test]
fn a_broken_snapshot_is_refused_and_the_live_data_is_untouched() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let shelf = world(&store);
    let mut broken = store.take_snapshot().unwrap();
    // A link to a Task the Snapshot does not hold.
    let links = broken
        .tables
        .iter_mut()
        .find(|t| t.name == "task_note_links")
        .unwrap();
    links.rows[0]["task_id"] = "nowhere".into();
    let before = store.take_snapshot().unwrap();
    assert!(store.restore_snapshot(&broken, "manual-1").is_err());
    let after = store.take_snapshot().unwrap();
    assert_eq!(after.tables, before.tables);
    assert_eq!(store.get_task(&shelf.id).unwrap().unwrap(), shelf);
    let coverage = store.feed_coverage().unwrap();
    assert!(coverage.unclassified.is_empty(), "{coverage:?}");
}

fn entry(kind: SnapshotKind, taken_at: i64) -> SnapshotEntry {
    SnapshotEntry {
        id: format!("{}-{taken_at}", kind.as_str()),
        kind,
        taken_at,
        size_bytes: None,
    }
}

#[test]
fn retention_keeps_7_daily_4_weekly_3_monthly_10_manual_and_every_pre_restore() {
    // 2026-12-10, a Thursday; one Daily a day back to September.
    let today = 20_797 * DAY;
    let mut all: Vec<SnapshotEntry> = (0..100)
        .map(|n| entry(SnapshotKind::Daily, today - n * DAY + 3_600_000))
        .collect();
    all.extend((0..12).map(|n| entry(SnapshotKind::Manual, today - n * 60_000)));
    all.extend((0..15).map(|n| entry(SnapshotKind::PreRestore, today - n * DAY)));
    let pruned = to_prune(&all, &TimeZone::UTC);
    let kept: Vec<&SnapshotEntry> = all.iter().filter(|e| !pruned.contains(&e.id)).collect();
    let count = |kind| kept.iter().filter(|e| e.kind == kind).count();
    // The rules overlap: 12-04..12-10 (7 days); weeks add 11-29 and 11-22
    // (12-06 and 12-10 are kept already); months add 11-30 and 10-31.
    assert_eq!(count(SnapshotKind::Daily), 7 + 2 + 2);
    assert_eq!(count(SnapshotKind::Manual), 10);
    assert_eq!(count(SnapshotKind::PreRestore), 15);
    // The two oldest Manual ones go.
    assert!(pruned.contains(&format!("manual-{}", today - 11 * 60_000)));
}

#[test]
fn a_daily_snapshot_is_due_once_a_day_on_the_accounts_calendar() {
    let jakarta = TimeZone::named("Asia/Jakarta").unwrap();
    // 2026-12-10 23:30 in Jakarta is 16:30 UTC.
    let late = 20_797 * DAY + 16 * 3_600_000 + 30 * 60_000;
    let taken = vec![entry(SnapshotKind::Daily, late)];
    // 23:50 the same evening: not due; 00:10 the next day in Jakarta: due,
    // though it is still the same date in UTC.
    assert!(!daily_due(&taken, late + 20 * 60_000, &jakarta));
    assert!(daily_due(&taken, late + 40 * 60_000, &jakarta));
    assert!(!daily_due(&taken, late + 40 * 60_000, &TimeZone::UTC));
    // A Manual one does not count as the day's Daily.
    let manual = vec![entry(SnapshotKind::Manual, late)];
    assert!(daily_due(&manual, late + 60_000, &jakarta));
    assert!(daily_due(&[], late, &jakarta));
}

#[test]
fn a_snapshot_id_says_when_and_what_it_is() {
    let made = SnapshotEntry::new(SnapshotKind::PreRestore, 1_796_910_356_883);
    assert!(
        made.id.starts_with("1796910356883-pre_restore-"),
        "{}",
        made.id
    );
    assert_eq!(SnapshotEntry::parse(&made.id), Some(made.clone()));
    let early = SnapshotEntry::new(SnapshotKind::Daily, 5);
    assert!(early.id < made.id, "ids sort by time");
    for bad in [
        "",
        "../x",
        "1796910356883-weekly-0a1b2c3d-0000-4000-8000-000000000000",
        "179691035688-daily-0a1b2c3d-0000-4000-8000-000000000000",
        "1796910356883-daily-not-a-uuid",
        "1796910356883-daily-0A1B2C3D-0000-4000-8000-000000000000",
    ] {
        assert_eq!(SnapshotEntry::parse(bad), None, "{bad}");
    }
}

#[test]
fn an_entry_carries_its_size_once_it_is_stored() {
    let made = SnapshotEntry::new(SnapshotKind::Manual, 1_796_910_356_883);
    assert_eq!(made.size_bytes, None);
    let sized = made.clone().with_size(4096);
    let json = serde_json::to_value(&sized).unwrap();
    assert_eq!(json["sizeBytes"], 4096);
    assert_eq!(json["takenAt"], 1_796_910_356_883_i64);
    // A list without sizes (an older Worker) still reads.
    let without_size: SnapshotEntry = serde_json::from_value(serde_json::json!({
        "id": made.id, "kind": "manual", "takenAt": made.taken_at
    }))
    .unwrap();
    assert_eq!(without_size, made);
    assert!(
        serde_json::to_value(&made)
            .unwrap()
            .get("sizeBytes")
            .is_none()
    );
}

#[test]
fn bytes_for_an_image_a_snapshot_names_must_be_exactly_its_own() {
    use tasknotes_core::task_images::StoredImage;
    let db = TestDb::new();
    let store = open(&db).unwrap();
    world(&store);
    let image = store.list_task_images().unwrap().remove(0);
    assert!(image.holds(PNG));
    let mut other = PNG.to_vec();
    other.push(0);
    assert!(!image.holds(&other));
    assert!(!image.holds(b"GIF89a"));
    let stored = StoredImage::of(&image.id, &image.task_id, "image/png", PNG).unwrap();
    assert_eq!((stored.size, stored.sha256), (image.size, image.sha256));
    assert!(StoredImage::of(&image.id, &image.task_id, "image/svg+xml", b"<svg/>").is_err());
}

/// Review finding, 2026-12-11: the Worker keeps a Pre-restore Snapshot only
/// once the core says the Snapshot can be restored, so a refused restore
/// leaves none behind.
#[test]
fn whether_a_snapshot_can_be_restored_is_known_before_anything_is_kept() {
    let db = TestDb::new();
    let desktop = open(&db).unwrap();
    task(&desktop, "Synthetic kept", None);
    let snapshot = desktop.take_snapshot().unwrap();
    desktop.check_restorable(&snapshot).unwrap();

    let older = Snapshot {
        schema_version: snapshot.schema_version - 1,
        ..snapshot.clone()
    };
    assert!(matches!(
        desktop.check_restorable(&older),
        Err(TaskError::SnapshotNotUsable)
    ));
    let ai = open_as(&db, Interface::Mcp).unwrap();
    assert!(matches!(
        ai.check_restorable(&snapshot),
        Err(TaskError::RestoreNotAllowed)
    ));
}
