//! Batch 6, Ticket 03: the one-time move of the data from before Accounts
//! (ADR 0020). The old file is from an older schema; the Account is the
//! core on a file, loading the Snapshot as its Durable Object does. The
//! same move runs against `wrangler dev` in the Worker's desktop suite.
//! Synthetic data only.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Value, json};
use tasknotes_client::moving::{self, IMAGES, MoveError, Target};
use tasknotes_client::remote::RemoteError;
use tasknotes_core::commands::{Envelope, Refusal};
use tasknotes_core::snapshot::Snapshot;
use tasknotes_core::task_images::{AddTaskImage, sha256_hex};
use tasknotes_core::tasks::{TaskError, TaskStore};

const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 1, 2,
];

fn run(store: &TaskStore, n: &mut u32, command: &str, args: Value) -> Value {
    *n += 1;
    let outcome = store
        .run_command(Envelope {
            command: command.into(),
            args,
            read_revision: store.feed_last_seq().unwrap(),
            client_change_id: format!("fixture-{n}"),
            ..Default::default()
        })
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

/// A database as the Mac app before Accounts left it: Tasks, a List, a
/// private Note, progress, an image, a Pomodoro Session, Removed items;
/// then made to look like schema v28.
fn old_database(path: &Path) {
    let store = TaskStore::open(path).unwrap();
    let mut n = 0;
    let list = run(&store, &mut n, "create_list", json!({"name": "Home"}));
    for title in ["Water plants", "Call the bank", "Book flights"] {
        run(
            &store,
            &mut n,
            "create_task",
            json!({"title": title, "description": "", "listIds": [list["id"]]}),
        );
    }
    let task = run(
        &store,
        &mut n,
        "create_task",
        json!({"title": "Packing", "description": "socks"}),
    );
    run(
        &store,
        &mut n,
        "record_progress",
        json!({"id": task["id"], "expectedRevision": task["revision"], "progress": 40, "note": "half"}),
    );
    let note = run(
        &store,
        &mut n,
        "create_note",
        json!({"markdown": "# Diary\nprivate"}),
    );
    run(
        &store,
        &mut n,
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "expectedRevision": note["revision"], "excludeFromAi": true}),
    );
    store
        .add_task_image(AddTaskImage {
            task_id: task["id"].as_str().unwrap().into(),
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        })
        .unwrap();
    run(
        &store,
        &mut n,
        "record_pomodoro_session",
        json!({"taskId": task["id"], "startedAt": 1_000_000, "endedAt": 2_500_000,
               "utcOffsetSeconds": 25_200, "plannedSeconds": 1_500, "overtimeSeconds": 0,
               "outcome": "finished", "stoppedAfterSeconds": null}),
    );
    drop(store);

    let conn = rusqlite::Connection::open(path).unwrap();
    let triggers: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'trigger'
             AND (name LIKE 'feed\\_%' ESCAPE '\\' OR name LIKE 'clock\\_%' ESCAPE '\\')",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for trigger in triggers {
        conn.execute_batch(&format!("DROP TRIGGER {trigger}"))
            .unwrap();
    }
    conn.execute_batch(
        "DROP VIEW IF EXISTS clock_stamp;
         DROP TABLE IF EXISTS field_clocks;
         DROP TABLE IF EXISTS overwritten_versions;
         DROP TABLE IF EXISTS account_settings;
         DROP TABLE IF EXISTS schema_meta;
         DROP TABLE IF EXISTS feed_state;
         DROP TABLE IF EXISTS change_feed;
         DROP TABLE IF EXISTS feed_capture;
         DROP TABLE IF EXISTS command_results;
         PRAGMA user_version = 28;",
    )
    .unwrap();
}

fn user_version(path: &Path) -> i64 {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn digest(path: &Path) -> String {
    sha256_hex(&std::fs::read(path).unwrap())
}

/// The Account: the core on a file, and the images' bytes it was given.
struct Account {
    store: TaskStore,
    images: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Account {
    fn new(path: &Path) -> Self {
        Self {
            store: TaskStore::open(path)
                .unwrap()
                .acting_account("acct-synthetic-move")
                .unwrap(),
            images: Mutex::default(),
        }
    }
}

fn refused(error: TaskError) -> RemoteError {
    RemoteError::Refused(Refusal {
        code: error.code().into(),
        message: error.to_string(),
    })
}

impl Target for Account {
    fn import(&self, snapshot: &Snapshot) -> Result<Vec<String>, RemoteError> {
        self.store
            .load_snapshot_into_empty(snapshot)
            .map_err(refused)?;
        Ok(snapshot.images.iter().map(|i| i.id.clone()).collect())
    }

    fn put_image(&self, id: &str, _media_type: &str, bytes: &[u8]) -> Result<(), RemoteError> {
        let image = self.store.task_image(id).map_err(refused)?;
        if !image.holds(bytes) {
            return Err(refused(TaskError::InvalidTaskImage));
        }
        self.images
            .lock()
            .unwrap()
            .insert(id.into(), bytes.to_vec());
        Ok(())
    }

    fn snapshot_now(&self) -> Result<Snapshot, RemoteError> {
        self.store.take_snapshot().map_err(refused)
    }
}

#[test]
fn every_table_travels_unchanged_and_the_old_file_is_never_written() {
    let mac = tempfile::tempdir().unwrap();
    let old = mac.path().join("tasknotes.db");
    old_database(&old);
    let before_digest = digest(&old);
    assert_eq!(user_version(&old), 28);

    let prepared = moving::prepare(&old, 1_765_400_000_000).unwrap();
    // The old file is as it was; its Backup is kept beside it.
    assert_eq!(digest(&old), before_digest);
    assert_eq!(user_version(&old), 28);
    assert_eq!(prepared.backup.parent().unwrap(), moving::kept_dir(&old));
    assert_eq!(digest(&prepared.backup).len(), 64);
    assert_eq!(user_version(&prepared.backup), 28);
    // The Snapshot comes from a copy upgraded to the latest schema.
    assert_eq!(prepared.before["tasks"], 4);
    assert_eq!(prepared.before["notes"], 1);
    assert_eq!(prepared.before[IMAGES], 1);
    assert_eq!(prepared.before["pomodoro_sessions"], 1);

    let online = tempfile::tempdir().unwrap();
    let account = Account::new(&online.path().join("account.db"));
    let report = moving::send(
        &prepared,
        &account,
        "acct-synthetic-move",
        1_765_400_001_000,
    )
    .unwrap();
    assert!(report.matches());
    assert_eq!(report.before, report.after);
    // Unchanged: every row as it was, not replayed.
    let theirs = account.store.take_snapshot().unwrap();
    assert_eq!(theirs.tables, prepared.snapshot.tables);
    assert_eq!(theirs.images, prepared.snapshot.images);
    assert_eq!(account.images.lock().unwrap().values().next().unwrap(), PNG);
    // Recorded beside the Backup.
    let moved = moving::moved(&old).unwrap();
    assert_eq!(moved.account_id, "acct-synthetic-move");
    assert_eq!(moved.report, report);

    // A second move into the Account, which holds something now, is refused.
    let again = moving::prepare(&old, 1_765_400_002_000).unwrap();
    assert!(matches!(
        moving::send(&again, &account, "acct-synthetic-move", 1_765_400_003_000),
        Err(MoveError::AccountNotEmpty)
    ));
    assert_eq!(digest(&old), before_digest);
    // The working copies are gone; the Backups stay.
    drop((prepared, again));
    let left: Vec<String> = std::fs::read_dir(moving::kept_dir(&old))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.ends_with("-wal") && !name.ends_with("-shm"))
        .collect();
    assert_eq!(left.len(), 3, "{left:?}");
}

#[test]
fn a_mac_without_old_data_has_nothing_to_move() {
    let mac = tempfile::tempdir().unwrap();
    assert!(matches!(
        moving::prepare(&mac.path().join("tasknotes.db"), 1),
        Err(MoveError::NothingToMove)
    ));
    assert!(moving::moved(&mac.path().join("tasknotes.db")).is_none());
}

/// The network drops after the rows arrived and before the images: trying
/// again finishes the move instead of being refused, and once finished a
/// further attempt is refused.
#[test]
fn a_move_cut_off_after_its_rows_is_finished_by_trying_again() {
    struct Cut<'a>(&'a Account, std::cell::Cell<bool>);
    impl Target for Cut<'_> {
        fn import(&self, snapshot: &Snapshot) -> Result<Vec<String>, RemoteError> {
            self.0.import(snapshot)
        }
        fn put_image(&self, id: &str, media_type: &str, bytes: &[u8]) -> Result<(), RemoteError> {
            if self.1.replace(false) {
                return Err(RemoteError::Unreachable("the network dropped".into()));
            }
            self.0.put_image(id, media_type, bytes)
        }
        fn snapshot_now(&self) -> Result<Snapshot, RemoteError> {
            self.0.snapshot_now()
        }
    }
    let mac = tempfile::tempdir().unwrap();
    let old = mac.path().join("tasknotes.db");
    old_database(&old);
    let cloud = tempfile::tempdir().unwrap();
    let account = Account::new(&cloud.path().join("account.db"));
    let cut = Cut(&account, std::cell::Cell::new(true));

    let first = moving::prepare(&old, 1_765_400_000_000).unwrap();
    assert!(matches!(
        moving::send(&first, &cut, "acct-synthetic-move", 1_765_400_001_000),
        Err(MoveError::Online(_))
    ));
    assert!(moving::moved(&old).is_none());
    assert!(account.images.lock().unwrap().is_empty());

    let again = moving::prepare(&old, 1_765_400_002_000).unwrap();
    let report = moving::send(&again, &cut, "acct-synthetic-move", 1_765_400_003_000).unwrap();
    assert_eq!(report.before, report.after);
    assert_eq!(account.images.lock().unwrap().values().next().unwrap(), PNG);
    assert!(moving::moved(&old).is_some());

    let third = moving::prepare(&old, 1_765_400_004_000).unwrap();
    assert!(matches!(
        moving::send(&third, &cut, "acct-synthetic-move", 1_765_400_005_000),
        Err(MoveError::AccountNotEmpty)
    ));
}
