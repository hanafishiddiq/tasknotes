//! Batch 6, Ticket 03: the Mac in an Account (ADR 0016), at the seam the
//! app uses: a `Session` over a Device Copy, its sender and follower
//! running against an Account in-process, with the network cut and back.
//! Synthetic data only.

mod support;
use support::*;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tasknotes_client::session::{ChangeError, ChangeKind, Event, Session};
use tasknotes_core::commands::Envelope;
use tasknotes_core::device_copy::DeviceCopy;
use tasknotes_core::tasks::{TaskQuery, TaskStore};

struct World {
    _dir: tempfile::TempDir,
    account_path: std::path::PathBuf,
    copy_path: std::path::PathBuf,
    account: TaskStore,
    network: Network,
    events: Arc<Mutex<Vec<(Instant, Event)>>>,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let account_path = dir.path().join("account.db");
    let copy_path = dir.path().join("copy.db");
    World {
        account: account(&account_path),
        account_path,
        copy_path,
        _dir: dir,
        network: Network::default(),
        events: Arc::default(),
    }
}

impl World {
    fn session(&self, grace: Duration) -> Session {
        let copy = DeviceCopy::open(&self.copy_path, ACCOUNT).unwrap();
        let remote = LocalRemote::new(account(&self.account_path), self.network.clone());
        let events = Arc::clone(&self.events);
        let mut session = Session::new(copy, Box::new(remote), grace, move |event| {
            events.lock().unwrap().push((Instant::now(), event));
        });
        session.start();
        assert!(
            eventually(Duration::from_secs(10), || !session.status().loading),
            "the copy is built"
        );
        session
    }

    fn events(&self) -> Vec<Event> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .map(|(_, e)| e.clone())
            .collect()
    }

    fn settled(&self, session: &Session) -> bool {
        eventually(Duration::from_secs(10), || {
            session.status().pending == 0
                && session.copy().last_seq().unwrap() == self.account.feed_last_seq().unwrap()
        })
    }
}

/// Another client's change, made on the Account directly.
fn elsewhere(path: &std::path::Path, command: &str, args: Value) -> Value {
    let store = other_client(path);
    let outcome = store
        .run_command(Envelope {
            command: command.into(),
            args,
            read_revision: store.feed_last_seq().unwrap(),
            client_change_id: format!("web:{}", uuid::Uuid::new_v4()),
        })
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

fn assert_same(copy: &TaskStore, account: &TaskStore) {
    let mine = copy.take_snapshot().unwrap();
    let theirs = account.take_snapshot().unwrap();
    for (a, b) in mine.tables.iter().zip(&theirs.tables) {
        assert_eq!(a.rows, b.rows, "table {} differs", a.name);
    }
}

#[test]
fn every_read_and_a_change_stay_off_the_network() {
    let w = world();
    elsewhere(
        &w.account_path,
        "create_task",
        json!({"title": "Synthetic seed", "description": ""}),
    );
    // Build the copy once, then stop everything that reaches the network.
    w.session(Duration::from_secs(30)).close();
    let copy = DeviceCopy::open(&w.copy_path, ACCOUNT).unwrap();
    // Not started: the test transport fails on any use.
    let session = Session::new(copy, Box::new(NoNetwork), Duration::from_secs(30), |_| {});
    let store = session.store();
    let page = store.query_tasks(&TaskQuery::default(), 50, None).unwrap();
    assert_eq!(page.items.len(), 1);
    let search = TaskQuery {
        text: "synthetic".into(),
        ..TaskQuery::default()
    };
    assert_eq!(store.query_tasks(&search, 50, None).unwrap().items.len(), 1);
    let id = &page.items[0].id;
    store.get_task(id).unwrap().unwrap();
    store.list_lists(100, None, false).unwrap();
    store.unfinished_counts().unwrap();
    // Timed in the bench, alone and optimised (`tasknotes-bench`).
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Added", "description": ""}),
        )
        .unwrap();
    assert_eq!(
        store
            .get_task(task["id"].as_str().unwrap())
            .unwrap()
            .unwrap()
            .title,
        "Added"
    );
    assert_eq!(session.status().pending, 1);
}

#[test]
fn a_change_reaches_the_account_and_the_copy_matches_it() {
    let w = world();
    let session = w.session(Duration::from_secs(30));
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Synthetic report", "description": ""}),
        )
        .unwrap();
    assert!(w.settled(&session));
    let id = task["id"].as_str().unwrap();
    assert_eq!(
        w.account.get_task(id).unwrap().unwrap().title,
        "Synthetic report"
    );
    assert_same(session.store(), &w.account);
}

#[test]
fn another_clients_change_arrives_within_a_second() {
    let w = world();
    let session = w.session(Duration::from_secs(30));
    let web = other_client(&w.account_path);
    for _ in 0..5 {
        let before = w.events.lock().unwrap().len();
        let sent = Instant::now();
        let task = web
            .run_command(Envelope {
                command: "create_task".into(),
                args: json!({"title": "From the website", "description": ""}),
                read_revision: web.feed_last_seq().unwrap(),
                client_change_id: format!("web:{}", uuid::Uuid::new_v4()),
            })
            .unwrap()
            .result
            .unwrap();
        let id = task["id"].as_str().unwrap().to_owned();
        assert!(eventually(Duration::from_secs(1), || {
            w.events.lock().unwrap()[before..].iter().any(|(_, e)| {
                matches!(e, Event::Applied(applied) if applied.created_tasks.contains(&id))
            })
        }));
        assert!(sent.elapsed() < Duration::from_secs(1));
        assert!(session.store().get_task(&id).unwrap().is_some());
    }
}

#[test]
fn a_short_loss_shows_nothing_and_a_long_one_is_offline_read_only() {
    let w = world();
    let grace = Duration::from_millis(600);
    let session = w.session(grace);
    assert!(eventually(grace * 3, || !session.status().offline));
    // A status worked out just before the cut may still be on its way.
    std::thread::sleep(Duration::from_millis(50));
    w.network.cut();
    let cut = w.events.lock().unwrap().len();
    let since_cut = || {
        w.events.lock().unwrap()[cut..]
            .iter()
            .map(|(_, e)| e.clone())
            .collect::<Vec<_>>()
    };
    // Within the grace nothing shows, and a change still waits to be sent.
    std::thread::sleep(grace / 3);
    assert!(!session.status().offline);
    session
        .change(
            ChangeKind::Edit,
            "create_list",
            json!({"name": "Before the drop"}),
        )
        .unwrap();
    assert!(
        !since_cut()
            .iter()
            .any(|e| matches!(e, Event::Status(s) if s.offline))
    );
    // Past it: Offline, read only.
    assert!(eventually(grace * 3, || since_cut()
        .iter()
        .any(|e| matches!(e, Event::Status(s) if s.offline))));
    assert!(session.status().offline);
    assert!(matches!(
        session.change(ChangeKind::Edit, "create_list", json!({"name": "Refused"})),
        Err(ChangeError::Offline)
    ));
    // Quick Capture and a finished Pomodoro Session are still taken.
    session
        .change(
            ChangeKind::QuickCapture,
            "create_task",
            json!({"title": "Captured offline", "description": ""}),
        )
        .unwrap();
    let ended = json!({
        "taskId": null, "startedAt": 1_000_000, "endedAt": 2_500_000, "utcOffsetSeconds": 25_200,
        "plannedSeconds": 1_500, "overtimeSeconds": 0, "outcome": "finished",
        "stoppedAfterSeconds": null
    });
    let recorded = session.change(
        ChangeKind::PomodoroSession,
        "record_pomodoro_session",
        ended,
    );
    assert!(recorded.is_ok(), "{recorded:?}");
    assert_eq!(session.status().pending, 3);
    // Back online: what waited is sent, and the feed resumes.
    w.network.restore();
    assert!(w.settled(&session));
    assert!(!session.status().offline);
    assert_same(session.store(), &w.account);
    let lists = w.account.list_lists(100, None, false).unwrap();
    assert!(lists.items.iter().any(|l| l.name == "Before the drop"));
    assert!(!lists.items.iter().any(|l| l.name == "Refused"));
}

#[test]
fn a_refused_change_is_taken_out_and_reported() {
    let w = world();
    let session = w.session(Duration::from_secs(30));
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Draft", "description": ""}),
        )
        .unwrap();
    assert!(w.settled(&session));
    w.network.cut();
    let id = task["id"].as_str().unwrap();
    session
        .change(
            ChangeKind::Edit,
            "update_task",
            json!({"id": id, "title": "Mine", "description": "", "expectedRevision": task["revision"]}),
        )
        .unwrap();
    elsewhere(
        &w.account_path,
        "update_task",
        json!({"id": id, "title": "Theirs", "description": "", "expectedRevision": task["revision"]}),
    );
    w.network.restore();
    assert!(w.settled(&session));
    assert!(w.events().iter().any(|e| matches!(
        e,
        Event::Refused { command, refusal, .. }
            if command == "update_task" && refusal.code == "revision_conflict"
    )));
    assert_eq!(
        session.store().get_task(id).unwrap().unwrap().title,
        "Theirs"
    );
    assert_same(session.store(), &w.account);
}

#[test]
fn a_restore_rebuilds_the_copy_and_reports_dropped_changes() {
    let w = world();
    let session = w.session(Duration::from_secs(30));
    w.network.cut();
    session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Written before the restore", "description": ""}),
        )
        .unwrap();
    w.account.mark_feed_restored().unwrap();
    w.network.restore();
    assert!(eventually(Duration::from_secs(10), || {
        w
        .events()
        .iter()
        .any(|e| matches!(e, Event::Dropped(dropped) if dropped[0].args["title"] == "Written before the restore"))
    }));
    assert!(w.settled(&session));
    assert!(w.events().contains(&Event::Rebuilt));
    assert_same(session.store(), &w.account);
}

#[test]
fn an_ended_session_stops_and_asks_to_sign_in() {
    let w = world();
    let _session = w.session(Duration::from_secs(30));
    w.network.end_session();
    assert!(eventually(Duration::from_secs(5), || w
        .events()
        .contains(&Event::SignedOut)));
}
