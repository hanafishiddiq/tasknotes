//! What the integration tests share.
//!
//! - [`TestDb`]: one synthetic database per test. Natively it is a file in a
//!   temporary folder. Inside a Durable Object (`crates/tasknotes-do-harness`
//!   runs every test there too) it is the object's own storage, a fresh one
//!   for each test. Open it with [`open`] or [`open_as`]; read or change its
//!   rows directly with [`sql`], which speaks the core's storage seam on
//!   both.
//! - [`BEFORE_V35`] and [`BEFORE_V29`]: for the tests that fake an older
//!   file, `BEFORE_V35` first.
//!
//! A test that can only run on a file is marked
//! `#[cfg(not(target_arch = "wasm32"))]`, with a comment saying why.
#![allow(dead_code)]

#[allow(unused_imports)]
pub use tasknotes_core::audit::Interface;
#[allow(unused_imports)]
pub use tasknotes_core::db::{
    Connection, Error as SqlError, OptionalExtension, Result as SqlResult, params, params_from_iter,
};
use tasknotes_core::tasks::{TaskError, TaskStore};

/// One isolated synthetic database.
pub struct TestDb {
    #[cfg(not(target_arch = "wasm32"))]
    dir: tempfile::TempDir,
    #[cfg(target_arch = "wasm32")]
    storage: wasm_bindgen::JsValue,
}

impl TestDb {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("a temporary folder for a synthetic database"),
        }
    }

    /// Inside a Durable Object a test has exactly one database: its own.
    #[cfg(target_arch = "wasm32")]
    pub fn new() -> Self {
        Self {
            storage: durable::take(),
        }
    }

    /// The database file. Only a file has one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("tasknotes.db")
    }

    /// The temporary folder the file is in, for tests that write next to it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn folder(&self) -> &std::path::Path {
        self.dir.path()
    }
}

/// Opens the database for the desktop, migrating it like the app does.
pub fn open(db: &TestDb) -> Result<TaskStore, TaskError> {
    open_as(db, Interface::Desktop)
}

/// Opens the database for one interface.
pub fn open_as(db: &TestDb, interface: Interface) -> Result<TaskStore, TaskError> {
    #[cfg(not(target_arch = "wasm32"))]
    return TaskStore::open_as(&db.path(), interface);
    #[cfg(target_arch = "wasm32")]
    return TaskStore::on_durable_object(db.storage.clone(), interface);
}

/// Opens the database as the Directory of Accounts (batch 6, Ticket 02).
pub fn open_directory(
    db: &TestDb,
) -> Result<tasknotes_core::directory::Directory, tasknotes_core::directory::DirectoryError> {
    #[cfg(not(target_arch = "wasm32"))]
    return tasknotes_core::directory::Directory::open(&db.path());
    #[cfg(target_arch = "wasm32")]
    return tasknotes_core::directory::Directory::on_durable_object(db.storage.clone());
}

/// A raw connection, to read or change rows the way no interface would.
pub fn sql(db: &TestDb) -> SqlResult<Connection> {
    #[cfg(not(target_arch = "wasm32"))]
    return Connection::open(&db.path());
    #[cfg(target_arch = "wasm32")]
    return tasknotes_core::db::Database::from_storage(db.storage.clone()).connect();
}

/// Times what a test prints about itself: `std::time::Instant` natively,
/// the Durable Object's clock inside one (where `Instant` does not exist).
pub struct Stopwatch {
    #[cfg(not(target_arch = "wasm32"))]
    started: std::time::Instant,
    #[cfg(target_arch = "wasm32")]
    started_ms: f64,
}

impl Stopwatch {
    pub fn start() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            started: std::time::Instant::now(),
            #[cfg(target_arch = "wasm32")]
            started_ms: js_sys::Date::now(),
        }
    }

    pub fn elapsed(&self) -> std::time::Duration {
        #[cfg(not(target_arch = "wasm32"))]
        return self.started.elapsed();
        #[cfg(target_arch = "wasm32")]
        return std::time::Duration::from_secs_f64(
            (js_sys::Date::now() - self.started_ms) / 1000.0,
        );
    }
}

/// The schema version a file records for older Tasknotes (`user_version`).
#[cfg(not(target_arch = "wasm32"))]
pub fn user_version(db: &TestDb) -> i64 {
    rusqlite::Connection::open(db.path())
        .and_then(|conn| conn.pragma_query_value(None, "user_version", |row| row.get(0)))
        .expect("read user_version")
}

/// The harness hands each test its Durable Object's storage.
#[cfg(target_arch = "wasm32")]
pub mod durable {
    use std::cell::RefCell;
    use wasm_bindgen::JsValue;

    thread_local! {
        static STORAGE: RefCell<Option<JsValue>> = const { RefCell::new(None) };
    }

    /// Called by the harness before it runs one test.
    pub fn give(storage: JsValue) {
        STORAGE.with(|slot| *slot.borrow_mut() = Some(storage));
    }

    pub(super) fn take() -> JsValue {
        STORAGE
            .with(|slot| slot.borrow_mut().take())
            .expect("a test inside a Durable Object has one database: TestDb::new ran twice")
    }
}

/// Takes out what schema v35 added (Ticket 07): first in a script that fakes
/// an older file, since its triggers name columns such scripts drop.
pub const BEFORE_V35: &str = "
     DROP TRIGGER IF EXISTS clock_tasks;
     DROP TRIGGER IF EXISTS clock_notes;
     DROP TRIGGER IF EXISTS clock_lists;
     DROP TRIGGER IF EXISTS clock_note_folders;
     DROP TRIGGER IF EXISTS clock_task_subtasks;
     DROP TRIGGER IF EXISTS clock_task_note_links;
     DROP TRIGGER IF EXISTS clock_task_list_links;
     DROP TRIGGER IF EXISTS clock_account_settings;
     DROP TRIGGER IF EXISTS clock_view_sorts;
     DROP TRIGGER IF EXISTS clock_task_list_links_new;
     DROP TRIGGER IF EXISTS clock_task_tags_insert;
     DROP TRIGGER IF EXISTS clock_task_tags_update;
     DROP TRIGGER IF EXISTS clock_task_tags_delete;
     DROP VIEW IF EXISTS clock_stamp;
     DROP TRIGGER IF EXISTS feed_field_clocks_insert;
     DROP TRIGGER IF EXISTS feed_field_clocks_update;
     DROP TRIGGER IF EXISTS feed_field_clocks_delete;
     DROP TRIGGER IF EXISTS feed_overwritten_versions_insert;
     DROP TRIGGER IF EXISTS feed_overwritten_versions_update;
     DROP TRIGGER IF EXISTS feed_overwritten_versions_delete;
     DROP TABLE IF EXISTS field_clocks;
     DROP TABLE IF EXISTS overwritten_versions;
     ALTER TABLE feed_state DROP COLUMN edit_at;
     ALTER TABLE feed_state DROP COLUMN writer;
     ALTER TABLE feed_state DROP COLUMN writer_name;
";

/// What schema v29 (`schema_meta`), v30 (the change feed) and v31 (the
/// Account's settings) added: a fixture runs it before setting an older
/// `user_version`, because a file from before them has none of it.
pub const BEFORE_V29: &str = "
     DROP TABLE IF EXISTS account_settings;
     DROP TABLE IF EXISTS schema_meta;
     DROP TABLE IF EXISTS feed_state;
     DROP TABLE IF EXISTS change_feed;
     DROP TABLE IF EXISTS feed_capture;
     DROP TABLE IF EXISTS command_results;
     DROP TRIGGER IF EXISTS feed_lists_insert;
     DROP TRIGGER IF EXISTS feed_lists_update;
     DROP TRIGGER IF EXISTS feed_lists_delete;
     DROP TRIGGER IF EXISTS feed_note_folders_insert;
     DROP TRIGGER IF EXISTS feed_note_folders_update;
     DROP TRIGGER IF EXISTS feed_note_folders_delete;
     DROP TRIGGER IF EXISTS feed_tags_insert;
     DROP TRIGGER IF EXISTS feed_tags_update;
     DROP TRIGGER IF EXISTS feed_tags_delete;
     DROP TRIGGER IF EXISTS feed_tasks_insert;
     DROP TRIGGER IF EXISTS feed_tasks_update;
     DROP TRIGGER IF EXISTS feed_tasks_delete;
     DROP TRIGGER IF EXISTS feed_notes_insert;
     DROP TRIGGER IF EXISTS feed_notes_update;
     DROP TRIGGER IF EXISTS feed_notes_delete;
     DROP TRIGGER IF EXISTS feed_task_list_links_insert;
     DROP TRIGGER IF EXISTS feed_task_list_links_update;
     DROP TRIGGER IF EXISTS feed_task_list_links_delete;
     DROP TRIGGER IF EXISTS feed_task_tags_insert;
     DROP TRIGGER IF EXISTS feed_task_tags_update;
     DROP TRIGGER IF EXISTS feed_task_tags_delete;
     DROP TRIGGER IF EXISTS feed_task_note_links_insert;
     DROP TRIGGER IF EXISTS feed_task_note_links_update;
     DROP TRIGGER IF EXISTS feed_task_note_links_delete;
     DROP TRIGGER IF EXISTS feed_task_subtasks_insert;
     DROP TRIGGER IF EXISTS feed_task_subtasks_update;
     DROP TRIGGER IF EXISTS feed_task_subtasks_delete;
     DROP TRIGGER IF EXISTS feed_task_images_insert;
     DROP TRIGGER IF EXISTS feed_task_images_update;
     DROP TRIGGER IF EXISTS feed_task_images_delete;
     DROP TRIGGER IF EXISTS feed_progress_entries_insert;
     DROP TRIGGER IF EXISTS feed_progress_entries_update;
     DROP TRIGGER IF EXISTS feed_progress_entries_delete;
     DROP TRIGGER IF EXISTS feed_pomodoro_sessions_insert;
     DROP TRIGGER IF EXISTS feed_pomodoro_sessions_update;
     DROP TRIGGER IF EXISTS feed_pomodoro_sessions_delete;
     DROP TRIGGER IF EXISTS feed_bulk_requests_insert;
     DROP TRIGGER IF EXISTS feed_bulk_requests_update;
     DROP TRIGGER IF EXISTS feed_bulk_requests_delete;
     DROP TRIGGER IF EXISTS feed_audit_entries_insert;
     DROP TRIGGER IF EXISTS feed_audit_entries_update;
     DROP TRIGGER IF EXISTS feed_audit_entries_delete;
     DROP TRIGGER IF EXISTS feed_retired_revisions_insert;
     DROP TRIGGER IF EXISTS feed_retired_revisions_update;
     DROP TRIGGER IF EXISTS feed_retired_revisions_delete;
     DROP TRIGGER IF EXISTS feed_view_sorts_insert;
     DROP TRIGGER IF EXISTS feed_view_sorts_update;
     DROP TRIGGER IF EXISTS feed_view_sorts_delete;
";
