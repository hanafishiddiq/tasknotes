//! Images in a Task's notes (owner, batch 4, 2026-11-18): an image pasted
//! into a Task's notes is kept in the database (so every backup holds it)
//! and the notes keep a short reference to it, `![image](tasknotes-image:ID)`.
//! An image is never deleted. Synthetic data only.

use std::path::Path;

use tasknotes_core::removed::SetRemoved;
use tasknotes_core::task_images::{AddTaskImage, image_reference};
use tasknotes_core::tasks::{CreateTask, Task, TaskStore};

/// The smallest PNG signature with a few bytes after it.
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16];

fn store_at(path: &Path) -> TaskStore {
    TaskStore::open(path).expect("open isolated synthetic Tasknotes DB")
}

fn task(store: &TaskStore) -> Task {
    store
        .create_task(CreateTask {
            title: "Synthetic shelf".into(),
            description: String::new(),
        })
        .unwrap()
}

fn add(
    store: &TaskStore,
    task: &Task,
    media_type: &str,
    bytes: &[u8],
) -> Result<tasknotes_core::task_images::TaskImage, tasknotes_core::tasks::TaskError> {
    store.add_task_image(AddTaskImage {
        task_id: task.id.clone(),
        media_type: media_type.into(),
        bytes: bytes.to_vec(),
    })
}

#[test]
fn an_image_is_kept_and_read_back_whole() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(&dir.path().join("t.db"));
    let shelf = task(&store);
    let image = add(&store, &shelf, "image/png", PNG).unwrap();
    assert_eq!(
        (
            image.task_id.as_str(),
            image.media_type.as_str(),
            image.size
        ),
        (shelf.id.as_str(), "image/png", PNG.len() as i64)
    );
    let (read, bytes) = store.read_task_image(&image.id).unwrap();
    assert_eq!(read, image);
    assert_eq!(bytes, PNG);
    assert_eq!(
        image_reference(&image.id),
        format!("![image](tasknotes-image:{})", image.id)
    );
    // Adding an image writes nothing on the Task itself: the notes hold the reference.
    assert_eq!(
        store.get_task(&shelf.id).unwrap().unwrap().revision,
        shelf.revision
    );
}

#[test]
fn only_real_images_of_the_kinds_the_window_shows_and_at_most_10_mb() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(&dir.path().join("t.db"));
    let shelf = task(&store);
    assert!(add(&store, &shelf, "image/jpeg", JPEG).is_ok());
    for (media_type, bytes) in [
        ("image/png", JPEG),                   // says PNG, is not
        ("image/svg+xml", b"<svg/>" as &[u8]), // can carry scripts
        ("text/plain", b"hello" as &[u8]),
        ("image/png", &[] as &[u8]),
    ] {
        let refused = add(&store, &shelf, media_type, bytes).unwrap_err();
        assert_eq!(refused.code(), "invalid_input", "{media_type}");
    }
    let mut big = PNG.to_vec();
    big.resize(10 * 1024 * 1024 + 1, 0);
    assert_eq!(
        add(&store, &shelf, "image/png", &big).unwrap_err().code(),
        "invalid_input"
    );
}

#[test]
fn a_removed_task_takes_no_new_images_but_keeps_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(&dir.path().join("t.db"));
    let shelf = task(&store);
    let image = add(&store, &shelf, "image/png", PNG).unwrap();
    store
        .set_task_removed(SetRemoved {
            id: shelf.id.clone(),
            expected_revision: shelf.revision,
            removed: true,
        })
        .unwrap();
    assert_eq!(
        add(&store, &shelf, "image/png", PNG).unwrap_err().code(),
        "removed"
    );
    assert!(store.read_task_image(&image.id).is_ok());
    assert_eq!(
        store.read_task_image("no-such-image").unwrap_err().code(),
        "not_found"
    );
}

#[test]
fn adding_an_image_is_audited() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(&dir.path().join("t.db"));
    let shelf = task(&store);
    let image = add(&store, &shelf, "image/png", PNG).unwrap();
    let entries = store
        .list_audit_entries(Some(&image.id), 10, None)
        .unwrap()
        .items;
    assert_eq!(entries[0].action.as_str(), "task.image.add");
}

#[test]
fn exports_carry_the_images_and_markdown_points_at_their_files() {
    use tasknotes_core::export::{ExportFormat, ExportRequest};
    use tasknotes_core::tasks::UpdateTask;
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(&dir.path().join("t.db"));
    let shelf = task(&store);
    let image = add(&store, &shelf, "image/png", PNG).unwrap();
    store
        .update_task(UpdateTask {
            id: shelf.id.clone(),
            title: shelf.title.clone(),
            description: format!("Before\n\n{}\n\nAfter", image_reference(&image.id)),
            expected_revision: shelf.revision,
        })
        .unwrap();

    let json = dir.path().join("out.json");
    store
        .export_data(ExportRequest {
            format: ExportFormat::Json,
            destination: json.clone(),
            include_private_notes: false,
        })
        .unwrap();
    let data: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(data["task_images"][0]["id"], image.id.as_str());
    // 12 bytes of PNG in Base64.
    assert_eq!(data["task_images"][0]["data_base64"], "iVBORw0KGgoAAAAN");

    let root = dir.path().join("md");
    store
        .export_data(ExportRequest {
            format: ExportFormat::Markdown,
            destination: root.clone(),
            include_private_notes: false,
        })
        .unwrap();
    let file = root.join(format!("Tasks/images/{}.png", image.id));
    assert_eq!(std::fs::read(&file).unwrap(), PNG);
    let inbox = std::fs::read_to_string(root.join("Tasks/Inbox.md")).unwrap();
    assert!(
        inbox.contains(&format!("![image](images/{}.png)", image.id)),
        "{inbox}"
    );
}

#[test]
fn an_image_copied_into_another_tasks_notes_exports_as_its_file_too() {
    use tasknotes_core::export::{ExportFormat, ExportRequest};
    use tasknotes_core::tasks::UpdateTask;
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(&dir.path().join("t.db"));
    let first = task(&store);
    let image = add(&store, &first, "image/png", PNG).unwrap();
    let second = task(&store);
    store
        .update_task(UpdateTask {
            id: second.id.clone(),
            title: "Synthetic copy".into(),
            description: image_reference(&image.id),
            expected_revision: second.revision,
        })
        .unwrap();
    let root = dir.path().join("md");
    store
        .export_data(ExportRequest {
            format: ExportFormat::Markdown,
            destination: root.clone(),
            include_private_notes: false,
        })
        .unwrap();
    let inbox = std::fs::read_to_string(root.join("Tasks/Inbox.md")).unwrap();
    assert!(!inbox.contains("tasknotes-image:"), "{inbox}");
    assert!(inbox.contains(&format!("![image](images/{}.png)", image.id)));
}

// A new Task's notes take images before the Task exists (batch 5, Ticket 04):
// the window holds them as drafts under keys of its own, and the Task and its
// images are written in one transaction.

mod new_task {
    use super::*;
    use tasknotes_core::task_images::DraftImage;
    use tasknotes_core::tasks::{CreateList, SetListRemoved};

    fn draft(key: &str, media_type: &str, bytes: &[u8]) -> DraftImage {
        DraftImage {
            key: key.into(),
            media_type: media_type.into(),
            bytes: bytes.to_vec(),
        }
    }

    fn image_rows(db: &Path) -> Vec<(String, String)> {
        let conn = rusqlite::Connection::open(db).unwrap();
        let mut statement = conn
            .prepare("SELECT id, task_id FROM task_images ORDER BY created_at, id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn task_count(store: &TaskStore) -> usize {
        store.list_tasks(100, None).unwrap().items.len()
    }

    #[test]
    fn the_task_and_its_images_are_written_together_and_the_notes_point_at_them() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = store_at(&db);
        let list = store
            .create_list(CreateList {
                name: "Synthetic Shelf".into(),
            })
            .unwrap();
        let created = store
            .create_task_with_images(
                CreateTask {
                    title: "Synthetic receipt".into(),
                    description: format!(
                        "Front\n\n{}\n\nBack\n\n{}",
                        image_reference("draft-1"),
                        image_reference("draft-2")
                    ),
                },
                Some(&list.id),
                vec![
                    draft("draft-1", "image/png", PNG),
                    draft("draft-2", "image/jpeg", JPEG),
                ],
            )
            .unwrap();
        assert_eq!(created.list_id.as_deref(), Some(list.id.as_str()));
        assert_eq!(created.revision, 1);

        let rows = image_rows(&db);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|(_, task_id)| task_id == &created.id));
        let ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        assert!(!ids.contains(&"draft-1") && !ids.contains(&"draft-2"));
        // The notes name the stored images, never the window's draft keys.
        let (png, _) = store.read_task_image(ids[0]).unwrap();
        let (first, second) = if png.media_type == "image/png" {
            (ids[0], ids[1])
        } else {
            (ids[1], ids[0])
        };
        assert_eq!(
            created.description,
            format!(
                "Front\n\n{}\n\nBack\n\n{}",
                image_reference(first),
                image_reference(second)
            )
        );
        assert_eq!(store.read_task_image(first).unwrap().1, PNG);
        assert_eq!(store.read_task_image(second).unwrap().1, JPEG);
        assert_eq!(
            store.get_task(&created.id).unwrap().unwrap().description,
            created.description
        );
    }

    #[test]
    fn a_refused_image_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = store_at(&db);
        let description = format!("{}\n\n{}", image_reference("a"), image_reference("b"));
        let too_large = {
            let mut bytes = PNG.to_vec();
            bytes.resize(10 * 1024 * 1024 + 1, 0);
            bytes
        };
        for bad in [
            draft("b", "image/png", JPEG),                   // says PNG, is not
            draft("b", "image/svg+xml", b"<svg/>" as &[u8]), // can carry scripts
            draft("b", "image/png", &too_large),
            draft("b", "image/png", &[]),
        ] {
            let error = store
                .create_task_with_images(
                    CreateTask {
                        title: "Synthetic refused".into(),
                        description: description.clone(),
                    },
                    None,
                    vec![draft("a", "image/png", PNG), bad],
                )
                .unwrap_err();
            assert_eq!(error.code(), "invalid_input", "{error}");
        }
        assert_eq!(task_count(&store), 0);
        assert!(image_rows(&db).is_empty());
    }

    #[test]
    fn a_removed_list_refuses_the_task_and_keeps_no_image() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = store_at(&db);
        let list = store
            .create_list(CreateList {
                name: "Synthetic Gone".into(),
            })
            .unwrap();
        store
            .set_list_removed(SetListRemoved {
                id: list.id.clone(),
                expected_revision: list.revision,
                removed: true,
            })
            .unwrap();
        assert!(
            store
                .create_task_with_images(
                    CreateTask {
                        title: "Synthetic late".into(),
                        description: image_reference("a"),
                    },
                    Some(&list.id),
                    vec![draft("a", "image/png", PNG)],
                )
                .is_err()
        );
        assert_eq!(task_count(&store), 0);
        assert!(image_rows(&db).is_empty());
    }

    #[test]
    fn a_draft_image_the_notes_no_longer_show_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = store_at(&db);
        let created = store
            .create_task_with_images(
                CreateTask {
                    title: "Synthetic changed mind".into(),
                    // "draft-1" was pasted, then deleted; "draft-10" shares its start.
                    description: format!("Kept {}", image_reference("draft-10")),
                },
                None,
                vec![
                    draft("draft-1", "image/png", PNG),
                    draft("draft-10", "image/jpeg", JPEG),
                ],
            )
            .unwrap();
        let rows = image_rows(&db);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            created.description,
            format!("Kept {}", image_reference(&rows[0].0))
        );
        assert_eq!(store.read_task_image(&rows[0].0).unwrap().1, JPEG);
    }

    #[test]
    fn without_images_it_is_an_ordinary_new_task() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = store_at(&db);
        let created = store
            .create_task_with_images(
                CreateTask {
                    title: "  Synthetic plain  ".into(),
                    description: "Just words".into(),
                },
                None,
                Vec::new(),
            )
            .unwrap();
        assert_eq!(created.title, "Synthetic plain");
        assert_eq!(created.description, "Just words");
        assert!(image_rows(&db).is_empty());
    }

    #[test]
    fn creating_with_images_is_audited_for_the_task_and_each_image() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = store_at(&db);
        let created = store
            .create_task_with_images(
                CreateTask {
                    title: "Synthetic audited".into(),
                    description: image_reference("k"),
                },
                None,
                vec![draft("k", "image/png", PNG)],
            )
            .unwrap();
        let task_entries = store
            .list_audit_entries(Some(&created.id), 10, None)
            .unwrap()
            .items;
        assert_eq!(task_entries[0].action.as_str(), "task.create");
        let image_id = &image_rows(&db)[0].0;
        let image_entries = store
            .list_audit_entries(Some(image_id), 10, None)
            .unwrap()
            .items;
        assert_eq!(image_entries[0].action.as_str(), "task.image.add");
    }

    #[test]
    fn notes_too_long_once_the_images_are_named_create_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = store_at(&db);
        // 19,970 characters, then a reference whose id is longer than its key.
        let description = format!("{}{}", "x".repeat(19_970), image_reference("k"));
        assert!(description.chars().count() <= 20_000);
        let error = store
            .create_task_with_images(
                CreateTask {
                    title: "Synthetic long".into(),
                    description,
                },
                None,
                vec![draft("k", "image/png", PNG)],
            )
            .unwrap_err();
        assert_eq!(error.code(), "invalid_input");
        assert_eq!(task_count(&store), 0);
        assert!(image_rows(&db).is_empty());
    }
}
