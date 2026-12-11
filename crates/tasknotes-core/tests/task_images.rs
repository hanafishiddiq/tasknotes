//! Images in a Task's notes (owner, batch 4, 2026-11-18): an image pasted
//! into a Task's notes is kept in the database (so every backup holds it)
//! and the notes keep a short reference to it, `![image](tasknotes-image:ID)`.
//! An image is never deleted. Synthetic data only.

mod support;
use support::*;

use tasknotes_core::removed::SetRemoved;
use tasknotes_core::task_images::{AddTaskImage, image_reference};
use tasknotes_core::tasks::{CreateTask, Task, TaskStore};

/// The smallest PNG signature with a few bytes after it.
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16];

fn store_at(path: &TestDb) -> TaskStore {
    open(path).expect("open isolated synthetic Tasknotes DB")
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
    let dir = TestDb::new();
    let store = store_at(&dir);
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
    let dir = TestDb::new();
    let store = store_at(&dir);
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
    let dir = TestDb::new();
    let store = store_at(&dir);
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
fn every_image_counts_toward_the_quota_a_removed_tasks_too() {
    let dir = TestDb::new();
    let store = store_at(&dir);
    assert_eq!(store.task_image_bytes().unwrap(), 0);
    let shelf = task(&store);
    add(&store, &shelf, "image/png", PNG).unwrap();
    add(&store, &shelf, "image/jpeg", JPEG).unwrap();
    store
        .set_task_removed(SetRemoved {
            id: shelf.id.clone(),
            expected_revision: shelf.revision,
            removed: true,
        })
        .unwrap();
    assert_eq!(
        store.task_image_bytes().unwrap(),
        (PNG.len() + JPEG.len()) as i64
    );
}

#[test]
fn adding_an_image_is_audited() {
    let dir = TestDb::new();
    let store = store_at(&dir);
    let shelf = task(&store);
    let image = add(&store, &shelf, "image/png", PNG).unwrap();
    let entries = store
        .list_audit_entries(Some(&image.id), 10, None)
        .unwrap()
        .items;
    assert_eq!(entries[0].action.as_str(), "task.image.add");
}

// Native only: it writes files, and a Durable Object has no file system.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn exports_carry_the_images_and_markdown_points_at_their_files() {
    use tasknotes_core::export::{ExportFormat, ExportRequest};
    use tasknotes_core::tasks::UpdateTask;
    let dir = TestDb::new();
    let store = store_at(&dir);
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

    let json = dir.folder().join("out.json");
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

    let root = dir.folder().join("md");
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

// Native only: it writes files, and a Durable Object has no file system.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_image_copied_into_another_tasks_notes_exports_as_its_file_too() {
    use tasknotes_core::export::{ExportFormat, ExportRequest};
    use tasknotes_core::tasks::UpdateTask;
    let dir = TestDb::new();
    let store = store_at(&dir);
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
    let root = dir.folder().join("md");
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
// the shell holds each one under a fresh UUID of its own, which the notes name
// it by, and the Task and its images are written in one transaction. The
// image is kept under that same id, so a copy of it pasted elsewhere before
// the Task was added still shows once it is.

mod new_task {
    use super::*;
    use tasknotes_core::task_images::DraftImage;
    use tasknotes_core::tasks::{CreateList, SetListRemoved};

    const K1: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const K2: &str = "aaaaaaaa-0000-4000-8000-000000000002";
    const K3: &str = "aaaaaaaa-0000-4000-8000-000000000003";

    fn draft(key: &str, media_type: &str, bytes: &[u8]) -> DraftImage {
        DraftImage {
            key: key.into(),
            media_type: media_type.into(),
            bytes: bytes.to_vec(),
        }
    }

    fn image_rows(db: &TestDb) -> Vec<(String, String)> {
        let conn = sql(db).unwrap();
        let mut statement = conn
            .prepare("SELECT id, task_id FROM task_images ORDER BY id")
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

    fn create(
        store: &TaskStore,
        description: String,
        list_id: Option<&str>,
        images: Vec<DraftImage>,
    ) -> Result<Task, tasknotes_core::tasks::TaskError> {
        store.create_task_with_images(
            CreateTask {
                title: "Synthetic receipt".into(),
                description,
            },
            list_id,
            images,
        )
    }

    #[test]
    fn the_task_and_its_images_are_written_together_under_the_ids_the_notes_name() {
        let dir = TestDb::new();
        let db = &dir;
        let store = store_at(db);
        let list = store
            .create_list(CreateList {
                name: "Synthetic Shelf".into(),
            })
            .unwrap();
        let description = format!(
            "Front\n\n{}\n\nBack\n\n{}",
            image_reference(K1),
            image_reference(K2)
        );
        let created = create(
            &store,
            description.clone(),
            Some(&list.id),
            vec![draft(K1, "image/png", PNG), draft(K2, "image/jpeg", JPEG)],
        )
        .unwrap();
        assert_eq!(created.list_id.as_deref(), Some(list.id.as_str()));
        assert_eq!(created.revision, 1);
        assert_eq!(created.description, description);
        assert_eq!(
            image_rows(db),
            vec![
                (K1.to_owned(), created.id.clone()),
                (K2.to_owned(), created.id.clone())
            ]
        );
        assert_eq!(store.read_task_image(K1).unwrap().1, PNG);
        assert_eq!(store.read_task_image(K2).unwrap().1, JPEG);
    }

    #[test]
    fn a_refused_image_creates_nothing() {
        let dir = TestDb::new();
        let db = &dir;
        let store = store_at(db);
        let description = format!("{}\n\n{}", image_reference(K1), image_reference(K2));
        let too_large = {
            let mut bytes = PNG.to_vec();
            bytes.resize(10 * 1024 * 1024 + 1, 0);
            bytes
        };
        for bad in [
            draft(K2, "image/png", JPEG),                   // says PNG, is not
            draft(K2, "image/svg+xml", b"<svg/>" as &[u8]), // can carry scripts
            draft(K2, "image/png", &too_large),
            draft(K2, "image/png", &[]),
            draft("not-a-uuid", "image/png", PNG), // only the shell's own keys
        ] {
            let error = create(
                &store,
                description.clone(),
                None,
                vec![draft(K1, "image/png", PNG), bad],
            )
            .unwrap_err();
            assert_eq!(error.code(), "invalid_input", "{error}");
        }
        assert_eq!(task_count(&store), 0);
        assert!(image_rows(db).is_empty());
    }

    #[test]
    fn a_removed_list_refuses_the_task_and_keeps_no_image() {
        let dir = TestDb::new();
        let db = &dir;
        let store = store_at(db);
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
            create(
                &store,
                image_reference(K1),
                Some(&list.id),
                vec![draft(K1, "image/png", PNG)],
            )
            .is_err()
        );
        assert_eq!(task_count(&store), 0);
        assert!(image_rows(db).is_empty());
    }

    #[test]
    fn a_draft_image_the_notes_no_longer_show_is_not_kept() {
        let dir = TestDb::new();
        let db = &dir;
        let store = store_at(db);
        // K1 was pasted, then deleted; K3 is still there.
        let created = create(
            &store,
            format!("Kept {}", image_reference(K3)),
            None,
            vec![draft(K1, "image/png", PNG), draft(K3, "image/jpeg", JPEG)],
        )
        .unwrap();
        assert_eq!(image_rows(db), vec![(K3.to_owned(), created.id)]);
    }

    #[test]
    fn a_draft_image_copied_into_another_tasks_notes_shows_there_once_added() {
        use tasknotes_core::tasks::UpdateTask;
        let dir = TestDb::new();
        let db = &dir;
        let store = store_at(db);
        let other = task(&store);
        // Copied from the draft into an open Task's notes before Add task.
        store
            .update_task(UpdateTask {
                id: other.id.clone(),
                title: other.title.clone(),
                description: image_reference(K1),
                expected_revision: other.revision,
            })
            .unwrap();
        create(
            &store,
            image_reference(K1),
            None,
            vec![draft(K1, "image/png", PNG)],
        )
        .unwrap();
        assert_eq!(store.read_task_image(K1).unwrap().1, PNG);
    }

    #[test]
    fn without_images_it_is_an_ordinary_new_task() {
        let dir = TestDb::new();
        let db = &dir;
        let store = store_at(db);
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
        assert!(image_rows(db).is_empty());
    }

    #[test]
    fn creating_with_images_is_audited_for_the_task_and_each_image() {
        let dir = TestDb::new();
        let db = &dir;
        let store = store_at(db);
        let created = create(
            &store,
            image_reference(K1),
            None,
            vec![draft(K1, "image/png", PNG)],
        )
        .unwrap();
        let task_entries = store
            .list_audit_entries(Some(&created.id), 10, None)
            .unwrap()
            .items;
        assert_eq!(task_entries[0].action.as_str(), "task.create");
        let image_entries = store.list_audit_entries(Some(K1), 10, None).unwrap().items;
        assert_eq!(image_entries[0].action.as_str(), "task.image.add");
    }

    #[test]
    fn an_image_id_already_kept_creates_nothing() {
        let db = TestDb::new();
        let store = store_at(&db);
        create(
            &store,
            image_reference(K1),
            None,
            vec![draft(K1, "image/png", PNG)],
        )
        .unwrap();
        assert!(
            create(
                &store,
                image_reference(K1),
                None,
                vec![draft(K1, "image/png", PNG)]
            )
            .is_err()
        );
        assert_eq!(task_count(&store), 1);
        assert_eq!(image_rows(&db).len(), 1);
    }
}
