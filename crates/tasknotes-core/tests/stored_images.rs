//! Batch 6, Ticket 01 (ADR 0020): online, an image's bytes live in R2 and
//! the Account's database keeps one row describing it (id, type, size,
//! SHA-256, created time). The Worker stores the bytes, then records the row
//! through `run_stored_image`, which only it calls: a client cannot claim
//! bytes it never sent. The ADR 0012 rules hold. Synthetic data only.

mod support;
use support::*;

use tasknotes_core::audit::{AuditAction, Interface};
use tasknotes_core::commands::{FeedRead, Outcome};
use tasknotes_core::removed::SetRemoved;
use tasknotes_core::task_images::{AddTaskImage, StoredImage, TASK_IMAGE_BYTES, sha256_hex};
use tasknotes_core::tasks::{CreateTask, Task, TaskError, TaskStore};

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
const IMAGE_ID: &str = "0b7f3c1e-5a52-4d0e-9a51-3f4a2b9c6d10";

fn task(store: &TaskStore) -> Task {
    store
        .create_task(CreateTask {
            title: "Synthetic shelf".into(),
            description: String::new(),
        })
        .unwrap()
}

fn stored(task: &Task) -> StoredImage {
    StoredImage {
        id: IMAGE_ID.into(),
        task_id: task.id.clone(),
        media_type: "image/png".into(),
        size: PNG.len() as i64,
        sha256: sha256_hex(PNG),
    }
}

fn record(store: &TaskStore, image: StoredImage, change: &str) -> Outcome {
    store.run_stored_image(image, 0, change.into()).unwrap()
}

#[test]
fn a_stored_image_keeps_its_description_and_its_bytes_stay_elsewhere() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let task = task(&store);
    let outcome = record(&store, stored(&task), "img-1");
    assert!(outcome.ok, "{outcome:?}");
    let image = outcome.result.unwrap();
    assert_eq!(image["id"], IMAGE_ID);
    assert_eq!(image["size"], PNG.len());
    assert_eq!(image["sha256"], sha256_hex(PNG));

    let kept = store.task_image(IMAGE_ID).unwrap();
    assert_eq!(kept.task_id, task.id);
    assert_eq!(kept.sha256, sha256_hex(PNG));
    assert!(matches!(
        store.read_task_image(IMAGE_ID),
        Err(TaskError::TaskImageElsewhere)
    ));
    assert_eq!(
        store
            .list_task_images()
            .unwrap()
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        [IMAGE_ID]
    );
    // Audited, and fed without bytes.
    let audit = store.list_audit_entries(None, 10, None).unwrap().items;
    assert!(
        audit
            .iter()
            .any(|e| e.action == AuditAction::TaskImageAdd && e.entity_id == IMAGE_ID)
    );
    let FeedRead::Entries { entries, .. } = store.feed_after(0, 10).unwrap() else {
        panic!("entries");
    };
    let row = entries
        .iter()
        .flat_map(|e| &e.rows)
        .find(|r| r.table == "task_images")
        .expect("the image row is fed");
    let row = row.row.as_ref().unwrap();
    assert_eq!(row["sha256"], sha256_hex(PNG));
    assert!(row.get("bytes").is_none());
}

#[test]
fn a_repeated_change_is_answered_from_the_first_and_kept_once() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let task = task(&store);
    let first = record(&store, stored(&task), "img-1");
    let mut again = stored(&task);
    again.id = "6f1d2b9a-8e1c-4b7a-9d3e-2c5f7a8b9c01".into();
    let second = record(&store, again, "img-1");
    assert!(second.replayed);
    assert_eq!(second.result, first.result);
    assert_eq!(store.list_task_images().unwrap().len(), 1);
}

#[test]
fn the_adr_0012_rules_hold_for_a_stored_image() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let task = task(&store);
    let refused = |image: StoredImage, change: &str| {
        let outcome = record(&store, image, change);
        assert!(!outcome.ok, "{change}: {outcome:?}");
        outcome.error.unwrap().code
    };
    let svg = StoredImage {
        media_type: "image/svg+xml".into(),
        ..stored(&task)
    };
    assert_eq!(refused(svg, "svg"), "invalid_input");
    let empty = StoredImage {
        size: 0,
        ..stored(&task)
    };
    assert_eq!(refused(empty, "empty"), "invalid_input");
    let large = StoredImage {
        size: TASK_IMAGE_BYTES as i64 + 1,
        ..stored(&task)
    };
    assert_eq!(refused(large, "large"), "invalid_input");
    let digest = StoredImage {
        sha256: "not a digest".into(),
        ..stored(&task)
    };
    assert_eq!(refused(digest, "digest"), "invalid_input");
    let id = StoredImage {
        id: "../escape".into(),
        ..stored(&task)
    };
    assert_eq!(refused(id, "id"), "invalid_input");
    let elsewhere = StoredImage {
        task_id: "no-such-task".into(),
        ..stored(&task)
    };
    assert_eq!(refused(elsewhere, "task"), "not_found");
    store
        .set_task_removed(SetRemoved {
            id: task.id.clone(),
            expected_revision: task.revision,
            removed: true,
        })
        .unwrap();
    assert_eq!(refused(stored(&task), "removed"), "removed");
    assert!(store.list_task_images().unwrap().is_empty());
}

#[test]
fn an_image_kept_in_the_file_also_records_its_size_and_digest() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let task = task(&store);
    let image = store
        .add_task_image(AddTaskImage {
            task_id: task.id.clone(),
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        })
        .unwrap();
    assert_eq!(image.size, PNG.len() as i64);
    assert_eq!(image.sha256, sha256_hex(PNG));
    assert_eq!(store.read_task_image(&image.id).unwrap().1, PNG);
}

#[test]
fn the_json_export_embeds_every_image_wherever_its_bytes_are() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let task = task(&store);
    let in_file = store
        .add_task_image(AddTaskImage {
            task_id: task.id.clone(),
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        })
        .unwrap();
    assert!(record(&store, stored(&task), "img-1").ok);
    let missing = store.export_json(false, &|_| None).unwrap_err();
    assert!(
        matches!(missing, TaskError::TaskImageElsewhere),
        "{missing:?}"
    );

    let bytes = |id: &str| (id == IMAGE_ID).then(|| PNG.to_vec());
    let json: serde_json::Value =
        serde_json::from_slice(&store.export_json(false, &bytes).unwrap()).unwrap();
    let images = json["task_images"].as_array().unwrap();
    assert_eq!(images.len(), 2);
    for image in images {
        assert_eq!(image["data_base64"], "iVBORw0KGgoAAAAN");
        assert!([in_file.id.as_str(), IMAGE_ID].contains(&image["id"].as_str().unwrap()));
    }
}

/// Review finding, 2026-12-11: ADR 0012 gives the CLI and MCP references
/// only, so neither may add an image, here or through the Worker.
#[test]
fn only_the_persons_own_windows_add_images() {
    let db = TestDb::new();
    let target = task(&open(&db).unwrap());
    for interface in [Interface::Cli, Interface::Mcp] {
        let ai = open_as(&db, interface).unwrap();
        let refused = record(&ai, stored(&target), &format!("ai-{}", interface.as_str()));
        assert!(!refused.ok);
        assert_eq!(refused.error.unwrap().code, "desktop_only");
        let direct = ai.add_task_image(AddTaskImage {
            task_id: target.id.clone(),
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        });
        assert!(matches!(direct, Err(TaskError::DesktopOnly)));
    }
    let web = open_as(&db, Interface::Web).unwrap();
    assert!(record(&web, stored(&target), "web-1").ok);
}
