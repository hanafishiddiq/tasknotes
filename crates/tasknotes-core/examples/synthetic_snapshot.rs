//! Prints a Snapshot of a small synthetic database made on a file
//! (rusqlite), with the bytes of its images, as JSON:
//! `{"snapshot": …, "images": {"<id>": [bytes…]}}`. The Worker's tests load
//! it into an empty Account to prove a Snapshot moves from a file to a
//! Durable Object byte for byte (batch 6, Ticket 01). Synthetic data only.

use std::collections::BTreeMap;

use tasknotes_core::audit::Interface;
use tasknotes_core::notes::CreateNote;
use tasknotes_core::task_images::AddTaskImage;
use tasknotes_core::tasks::{CreateList, CreateTask, RecordProgress, TaskStore};

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];

fn main() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let store = TaskStore::open_as(&dir.path().join("synthetic.sqlite"), Interface::Desktop)
        .expect("a synthetic database");
    let list = store
        .create_list(CreateList {
            name: "Synthetic garden".into(),
        })
        .unwrap();
    let task = store
        .create_task_in_list(
            CreateTask {
                title: "Synthetic: plant the beans".into(),
                description: "Synthetic notes, café, 1.5 m apart".into(),
            },
            Some(&list.id),
        )
        .unwrap();
    store
        .record_progress(RecordProgress {
            id: task.id.clone(),
            expected_revision: task.revision,
            status: None,
            progress: Some(25),
            next_step: Some("Synthetic: water".into()),
            note: Some("Synthetic progress".into()),
        })
        .unwrap();
    store
        .add_task_image(AddTaskImage {
            task_id: task.id.clone(),
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        })
        .unwrap();
    let note = store
        .create_note(CreateNote {
            markdown: "# Synthetic seeds\n\nBeans, peas".into(),
            folder_id: None,
        })
        .unwrap();
    store.link_note(&task.id, &note.id).unwrap();

    let snapshot = store.take_snapshot().unwrap();
    let images: BTreeMap<String, Vec<u8>> = snapshot
        .images
        .iter()
        .map(|image| {
            (
                image.id.clone(),
                store.read_task_image(&image.id).unwrap().1,
            )
        })
        .collect();
    let out = serde_json::json!({"snapshot": snapshot, "images": images});
    println!("{out}");
}
