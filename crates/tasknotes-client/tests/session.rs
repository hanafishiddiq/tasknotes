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
    // Long enough that a loaded machine's late wake-ups stay inside it.
    let grace = Duration::from_secs(2);
    let session = w.session(grace);
    // Following the feed before the cut: another client's change arrives
    // through it. Until then the grace counts from the start, not the cut.
    elsewhere(
        &w.account_path,
        "create_list",
        json!({"name": "Through the feed"}),
    );
    assert!(w.settled(&session));
    assert!(!session.status().offline);
    // A status worked out just before the cut may still be on its way.
    std::thread::sleep(Duration::from_millis(50));
    w.network.cut();
    let cut_at = Instant::now();
    let cut = w.events.lock().unwrap().len();
    let since_cut = || {
        w.events.lock().unwrap()[cut..]
            .iter()
            .map(|(_, e)| e.clone())
            .collect::<Vec<_>>()
    };
    // Within the grace nothing shows, and a change still waits to be sent.
    std::thread::sleep(grace / 10);
    let status = session.status();
    assert!(!status.offline || cut_at.elapsed() >= grace);
    session
        .change(
            ChangeKind::Edit,
            "create_list",
            json!({"name": "Before the drop"}),
        )
        .unwrap();
    // Past it: Offline, read only, and never before the grace was up.
    assert!(eventually(grace * 3, || since_cut()
        .iter()
        .any(|e| matches!(e, Event::Status(s) if s.offline))));
    let shown = w.events.lock().unwrap()[cut..]
        .iter()
        .find(|(_, e)| matches!(e, Event::Status(s) if s.offline))
        .map(|(at, _)| *at)
        .unwrap();
    assert!(
        shown >= cut_at + grace,
        "Offline showed {:?} after the cut",
        shown - cut_at
    );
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
    // The copy lets the change go a moment before the event is told.
    assert!(eventually(Duration::from_secs(10), || w
        .events()
        .iter()
        .any(|e| matches!(
            e,
            Event::Refused { command, refusal, .. }
                if command == "update_task" && refusal.code == "revision_conflict"
        ))));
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

fn percentiles(mut samples: Vec<f64>) -> (f64, f64, f64) {
    samples.sort_by(f64::total_cmp);
    let at = |p: usize| samples[(samples.len() * p / 100).min(samples.len() - 1)];
    (at(50), at(95), *samples.last().unwrap())
}

/// The budget at this seam with a synthetic 5,000-Task Account (Ticket 03):
/// building the copy, a list page and a search read from it, and the
/// feedback of a change (applied to the copy, the command left to send).
/// Run with `cargo test --release --test session budget -- --ignored
/// --nocapture`; it prints `BUDGET …` lines and checks the targets.
#[test]
#[ignore = "a measurement; run on purpose"]
fn budget_with_five_thousand_tasks() {
    let w = world();
    for i in 0..5_000 {
        elsewhere(
            &w.account_path,
            "create_task",
            json!({"title": format!("Synthetic task {i} garden paint"), "description": "fixture"}),
        );
    }
    let built = Instant::now();
    let session = w.session(Duration::from_secs(30));
    println!(
        "BUDGET build copy of 5000 Tasks: {:.0} ms",
        built.elapsed().as_secs_f64() * 1e3
    );

    let time = |f: &dyn Fn()| {
        let started = Instant::now();
        f();
        started.elapsed().as_secs_f64() * 1e3
    };
    let page: Vec<f64> = (0..200)
        .map(|_| {
            time(&|| {
                drop(
                    session
                        .store()
                        .query_tasks(&TaskQuery::default(), 50, None)
                        .unwrap(),
                )
            })
        })
        .collect();
    let search = TaskQuery {
        text: "garden".into(),
        ..TaskQuery::default()
    };
    let found: Vec<f64> = (0..200)
        .map(|_| time(&|| drop(session.store().query_tasks(&search, 50, None).unwrap())))
        .collect();
    let ids: Vec<String> = session
        .store()
        .query_tasks(&TaskQuery::default(), 100, None)
        .unwrap()
        .items
        .into_iter()
        .map(|task| task.id)
        .collect();
    let feedback: Vec<f64> = ids
        .iter()
        .map(|id| {
            time(&|| {
                session
                    .change(
                        ChangeKind::Edit,
                        "update_task",
                        json!({"id": id, "title": "Synthetic edited", "description": "", "expectedRevision": 1}),
                    )
                    .unwrap();
            })
        })
        .collect();
    // One at a time, as a person makes them: each after the last settled.
    assert!(w.settled(&session));
    let mut next = Vec::new();
    let mut cursor = None;
    while next.len() < 50 {
        let page = session
            .store()
            .query_tasks(&TaskQuery::default(), 100, cursor.as_deref())
            .unwrap();
        next.extend(
            page.items
                .into_iter()
                .filter(|task| task.revision == 1)
                .map(|task| task.id),
        );
        cursor = page.next_cursor;
    }
    next.truncate(50);
    let single: Vec<f64> = next
        .iter()
        .map(|id| {
            let took = time(&|| {
                session
                    .change(
                        ChangeKind::Edit,
                        "update_task",
                        json!({"id": id, "title": "Synthetic one edit", "description": "", "expectedRevision": 1}),
                    )
                    .unwrap();
            });
            assert!(w.settled(&session));
            took
        })
        .collect();
    for (name, samples, target) in [
        ("list page (50 of 5000)", page, 50.0),
        ("search page", found, 50.0),
        ("change feedback, a burst of 100", feedback, 100.0),
        ("change feedback, one at a time", single, 100.0),
    ] {
        let (p50, p95, max) = percentiles(samples);
        println!(
            "BUDGET {name}: p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms (target {target} ms)"
        );
        assert!(p95 < target, "{name}: p95 {p95} ms");
    }
    assert!(w.settled(&session));
    session.close();
}
