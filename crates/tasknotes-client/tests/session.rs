//! Batch 6, Ticket 03: the Mac in an Account (ADR 0016), at the seam the
//! app uses: a `Session` over a Device Copy, its sender and follower
//! running against an Account in-process, with the network cut and back.
//! Synthetic data only.

mod support;
use support::*;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tasknotes_client::session::{ChangeError, ChangeKind, Event, Session};
use tasknotes_core::audit::Interface;
use tasknotes_core::commands::Envelope;
use tasknotes_core::device_copy::DeviceCopy;
use tasknotes_core::task_images::AddTaskImage;
use tasknotes_core::tasks::{TaskQuery, TaskStore};

/// The Account's clock in the tests that fake it, and a minute.
const T: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];

/// At most this many Worlds at once. Every session thread opens SQLite
/// connections in a loop, and each open parses the schema under SQLite's
/// one allocator lock: a dozen sessions starting together would starve
/// each other past the tests' waits.
const WORLDS_AT_ONCE: usize = 3;

static WORLDS: (Mutex<usize>, std::sync::Condvar) = (Mutex::new(0), std::sync::Condvar::new());

/// A place among the Worlds running at once, given back when dropped.
struct Turn;

impl Turn {
    fn take() -> Self {
        let (count, freed) = &WORLDS;
        let mut count = freed
            .wait_while(count.lock().unwrap_or_else(|p| p.into_inner()), |n| {
                *n >= WORLDS_AT_ONCE
            })
            .unwrap_or_else(|p| p.into_inner());
        *count += 1;
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let (count, freed) = &WORLDS;
        *count.lock().unwrap_or_else(|p| p.into_inner()) -= 1;
        freed.notify_one();
    }
}

struct World {
    _dir: tempfile::TempDir,
    account_path: std::path::PathBuf,
    copy_path: std::path::PathBuf,
    account: TaskStore,
    network: Network,
    events: Arc<Mutex<Vec<(Instant, Event)>>>,
    images: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    /// Last, so it is given back after everything else is gone.
    _turn: Turn,
}

fn world() -> World {
    let turn = Turn::take();
    let dir = tempfile::tempdir().unwrap();
    let account_path = dir.path().join("account.db");
    let copy_path = dir.path().join("copy.db");
    World {
        _turn: turn,
        account: account(&account_path),
        account_path,
        copy_path,
        _dir: dir,
        network: Network::default(),
        events: Arc::default(),
        images: Arc::default(),
    }
}

impl World {
    fn session(&self, grace: Duration) -> Session {
        self.session_at(grace, None)
    }

    /// A session whose device clock reads `device` and whose Account's
    /// clock reads `account`, when given.
    fn session_at(&self, grace: Duration, clocks: Option<(i64, i64)>) -> Session {
        let mut copy = DeviceCopy::open(&self.copy_path, ACCOUNT).unwrap();
        let remote = LocalRemote::new(account(&self.account_path), self.network.clone())
            .sharing_images(Arc::clone(&self.images));
        if let Some((device, at)) = clocks {
            copy = copy.with_clock(move || device);
            remote.set_account_time(at);
        }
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

    /// Waits past the longest pause between tries (`RETRY_MAX`, 10 s): a
    /// session cut off for a while may take that long to try again.
    fn settled(&self, session: &Session) -> bool {
        eventually(Duration::from_secs(20), || {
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
            ..Default::default()
        })
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

/// The website's change, made online at `at` by the Account's clock.
fn elsewhere_at(path: &std::path::Path, command: &str, args: Value, at: i64) -> Value {
    let store = other_client(path);
    let outcome = store
        .run_command_at(
            Envelope {
                command: command.into(),
                args,
                read_revision: store.feed_last_seq().unwrap(),
                client_change_id: format!("web:{}", uuid::Uuid::new_v4()),
                edited_at: Some(at),
                ..Default::default()
            },
            at,
        )
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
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
    let mut took = Vec::new();
    for _ in 0..5 {
        let before = w.events.lock().unwrap().len();
        let sent = Instant::now();
        let task = web
            .run_command(Envelope {
                command: "create_task".into(),
                args: json!({"title": "From the website", "description": ""}),
                read_revision: web.feed_last_seq().unwrap(),
                client_change_id: format!("web:{}", uuid::Uuid::new_v4()),
                ..Default::default()
            })
            .unwrap()
            .result
            .unwrap();
        let id = task["id"].as_str().unwrap().to_owned();
        assert!(eventually(Duration::from_secs(10), || {
            w.events.lock().unwrap()[before..].iter().any(|(_, e)| {
                matches!(e, Event::Applied(applied) if applied.created_tasks.contains(&id))
            })
        }));
        took.push(sent.elapsed());
        assert!(session.store().get_task(&id).unwrap().is_some());
    }
    // The middle one: a shared machine may hold a single write up for a
    // second by itself, and a path that is slow is slow every time.
    took.sort();
    assert!(took[2] < Duration::from_secs(1), "{took:?}");
}

#[test]
fn a_short_loss_shows_nothing_and_a_long_one_is_offline_and_takes_every_edit() {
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
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Pack", "description": ""}),
        )
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    let subtask = session
        .change(
            ChangeKind::Edit,
            "add_subtask",
            json!({"taskId": id, "text": "Socks"}),
        )
        .unwrap();
    let note = session
        .change(ChangeKind::Edit, "create_note", json!({"markdown": "Trip"}))
        .unwrap();
    let ai = TaskStore::open_as(&w.account_path, Interface::Mcp)
        .unwrap()
        .acting_account(ACCOUNT)
        .unwrap()
        .acting_key("Synthetic agent")
        .unwrap();
    assert!(w.settled(&session));
    let asked = ai
        .run_command(Envelope {
            command: "request_bulk".into(),
            args: json!({"action": {"action": "remove_tasks"}, "ids": [id]}),
            read_revision: ai.feed_last_seq().unwrap(),
            client_change_id: "agent:bulk-1".into(),
            ..Default::default()
        })
        .unwrap();
    let request = asked.result.unwrap()["request"]["id"].clone();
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
    // Past it: Offline, and never before the grace was up.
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
    // Every kind of edit is taken, as online: rename, tick, write, move,
    // remove, and the rest the window offers (ADR 0021).
    let task = session.store().get_task(&id).unwrap().unwrap();
    let renamed = session
        .change(
            ChangeKind::Edit,
            "update_task",
            json!({"id": id, "title": "Pack the bags", "description": "", "expectedRevision": task.revision}),
        )
        .unwrap();
    session
        .change(
            ChangeKind::Edit,
            "update_subtask",
            json!({"id": subtask["id"], "expectedRevision": subtask["revision"], "done": true}),
        )
        .unwrap();
    session
        .change(
            ChangeKind::Edit,
            "update_note",
            json!({"id": note["id"], "markdown": "Trip\n- tickets", "expectedRevision": note["revision"]}),
        )
        .unwrap();
    let list = session
        .change(ChangeKind::Edit, "create_list", json!({"name": "Travel"}))
        .unwrap();
    let moved = session
        .change(
            ChangeKind::Edit,
            "move_task",
            json!({"id": id, "expectedRevision": renamed["revision"], "listId": list["id"]}),
        )
        .unwrap();
    session
        .change(
            ChangeKind::Edit,
            "set_task_removed",
            json!({"id": id, "expectedRevision": moved["revision"], "removed": true}),
        )
        .unwrap();
    // Quick Capture and a finished Pomodoro Session too.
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
    // Only a Bulk Change's decision waits for Tasknotes online.
    for decision in ["approve_bulk_request", "decline_bulk_request"] {
        assert!(matches!(
            session.change(ChangeKind::Edit, decision, json!({"id": request})),
            Err(ChangeError::Offline)
        ));
    }
    assert_eq!(session.status().pending, 9);
    // Back online: what waited is sent in order, and the feed resumes.
    w.network.restore();
    assert!(w.settled(&session));
    assert!(!session.status().offline);
    assert_same(session.store(), &w.account);
    let on_account = w.account.get_task(&id).unwrap().unwrap();
    assert_eq!(on_account.title, "Pack the bags");
    assert_eq!(on_account.list_id.as_deref(), list["id"].as_str());
    assert!(on_account.removed);
    let lists = w.account.list_lists(100, None, true).unwrap();
    assert!(lists.items.iter().any(|l| l.name == "Before the drop"));
    assert_eq!(
        w.account
            .get_note(note["id"].as_str().unwrap())
            .unwrap()
            .unwrap()
            .markdown,
        "Trip\n- tickets"
    );
}

#[test]
fn a_refused_change_is_taken_out_and_reported() {
    let w = world();
    let session = w.session(Duration::from_secs(30));
    let alpha = session
        .change(ChangeKind::Edit, "create_list", json!({"name": "Alpha"}))
        .unwrap();
    let beta = session
        .change(ChangeKind::Edit, "create_list", json!({"name": "Beta"}))
        .unwrap();
    assert!(w.settled(&session));
    w.network.cut();
    // Moving Alpha into Beta, while elsewhere Beta went into Alpha: a loop
    // the Account still refuses, as it refuses a limit.
    session
        .change(
            ChangeKind::Edit,
            "move_list",
            json!({"id": alpha["id"], "expectedRevision": alpha["revision"], "parentId": beta["id"]}),
        )
        .unwrap();
    elsewhere(
        &w.account_path,
        "move_list",
        json!({"id": beta["id"], "expectedRevision": beta["revision"], "parentId": alpha["id"]}),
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
                if command == "move_list" && refusal.code == "invalid_input"
        ))));
    assert_same(session.store(), &w.account);
}

#[test]
fn a_skewed_device_clock_is_corrected_and_the_losing_edit_is_kept() {
    let w = world();
    // The Mac's clock runs an hour fast. Its first answer tells it so.
    let hour = 60 * MINUTE;
    let session = w.session_at(Duration::from_secs(30), Some((T + hour, T)));
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Book the hotel", "description": ""}),
        )
        .unwrap();
    assert!(w.settled(&session));
    // The feed may settle the change a moment before its answer, which the
    // clock is measured from, arrives.
    assert!(eventually(Duration::from_secs(10), || {
        session.copy().clock_offset().unwrap() == -hour
    }));
    w.network.cut();
    // Offline, the Mac renames it (by its own clock an hour on, so a
    // minute or so by the Account's); the phone renames it five minutes on.
    session
        .change(
            ChangeKind::Edit,
            "update_task",
            json!({"id": task["id"], "title": "Book the hotel (Mac)", "description": "", "expectedRevision": task["revision"]}),
        )
        .unwrap();
    elsewhere_at(
        &w.account_path,
        "update_task",
        json!({"id": task["id"], "title": "Book the hotel (phone)", "description": "", "expectedRevision": task["revision"]}),
        T + 5 * MINUTE,
    );
    w.network.restore();
    assert!(w.settled(&session));
    // Corrected, the Mac's edit was the earlier: the phone's stands, and
    // the Mac's is kept, told once.
    let id = task["id"].as_str().unwrap();
    assert_eq!(
        w.account.get_task(id).unwrap().unwrap().title,
        "Book the hotel (phone)"
    );
    let kept = w.account.list_overwritten(false).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].value["title"], "Book the hotel (Mac)");
    assert_eq!(kept[0].edited_at, T);
    assert!(eventually(Duration::from_secs(10), || w
        .events()
        .contains(&Event::Overwritten(1))));
    assert_same(session.store(), &w.account);
}

#[test]
fn a_mac_away_past_the_feeds_thirty_days_rebuilds_and_still_sends() {
    let w = world();
    let session = w.session(Duration::from_secs(30));
    assert!(w.settled(&session));
    w.network.cut();
    session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Written on a long trip", "description": ""}),
        )
        .unwrap();
    // Meanwhile the Account moved on and forgot the feed this Mac read.
    elsewhere(&w.account_path, "create_list", json!({"name": "Later"}));
    elsewhere(
        &w.account_path,
        "create_list",
        json!({"name": "Later still"}),
    );
    let thirty_one_days = 31 * 24 * 60 * MINUTE;
    w.account
        .prune_feed_at(now_millis() + thirty_one_days)
        .unwrap();
    w.network.restore();
    assert!(eventually(Duration::from_secs(10), || w
        .events()
        .contains(&Event::Rebuilt)));
    assert!(w.settled(&session));
    let page = w
        .account
        .query_tasks(&TaskQuery::default(), 50, None)
        .unwrap();
    assert!(
        page.items
            .iter()
            .any(|t| t.title == "Written on a long trip")
    );
    assert_same(session.store(), &w.account);
}

#[test]
fn a_restore_keeps_pending_changes_as_overwritten_versions() {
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
    assert!(w.settled(&session));
    assert!(w.events().contains(&Event::Rebuilt));
    // Not applied: the Restore was the person's choice. Kept instead, so
    // it can be brought back from Settings › Overwritten.
    let page = w
        .account
        .query_tasks(&TaskQuery::default(), 50, None)
        .unwrap();
    assert!(page.items.is_empty());
    let kept = w.account.list_overwritten(false).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].field, "new");
    assert!(
        kept[0]
            .value
            .to_string()
            .contains("Written before the restore")
    );
    assert_same(session.store(), &w.account);
}

#[test]
fn pending_changes_survive_a_restart() {
    let w = world();
    let session = w.session(Duration::from_secs(30));
    assert!(w.settled(&session));
    w.network.cut();
    session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Typed before quitting", "description": ""}),
        )
        .unwrap();
    session.close();
    // The app opens again, online.
    w.network.restore();
    let session = w.session(Duration::from_secs(30));
    assert!(w.settled(&session));
    let page = w
        .account
        .query_tasks(&TaskQuery::default(), 50, None)
        .unwrap();
    assert!(
        page.items
            .iter()
            .any(|t| t.title == "Typed before quitting")
    );
    assert_same(session.store(), &w.account);
}

#[test]
fn an_image_added_offline_is_uploaded_once_back() {
    let w = world();
    let session = w.session(Duration::from_millis(200));
    assert!(w.settled(&session));
    w.network.cut();
    assert!(eventually(Duration::from_secs(5), || session
        .status()
        .offline));
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Receipt", "description": ""}),
        )
        .unwrap();
    let image_id = uuid::Uuid::new_v4().to_string();
    session
        .add_image(
            &image_id,
            AddTaskImage {
                task_id: task["id"].as_str().unwrap().into(),
                media_type: "image/png".into(),
                bytes: PNG.to_vec(),
            },
        )
        .unwrap();
    // Shown from the Mac meanwhile.
    assert_eq!(session.read_image(&image_id).unwrap().1, PNG);
    assert!(w.images.lock().unwrap().is_empty());
    w.network.restore();
    assert!(w.settled(&session));
    assert_eq!(w.images.lock().unwrap().get(&image_id).unwrap(), PNG);
    assert_same(session.store(), &w.account);
}

#[test]
fn an_image_waiting_across_a_restore_is_added_and_holds_nothing_up() {
    let w = world();
    let task = elsewhere(
        &w.account_path,
        "create_task",
        json!({"title": "Frame the photo", "description": ""}),
    );
    let session = w.session(Duration::from_secs(30));
    assert!(w.settled(&session));
    w.network.cut();
    let image_id = uuid::Uuid::new_v4().to_string();
    session
        .add_image(
            &image_id,
            AddTaskImage {
                task_id: task["id"].as_str().unwrap().into(),
                media_type: "image/png".into(),
                bytes: PNG.to_vec(),
            },
        )
        .unwrap();
    session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Written after the photo", "description": ""}),
        )
        .unwrap();
    w.account.mark_feed_restored().unwrap();
    w.network.restore();
    // The image is added, the change behind it kept; nothing loops.
    assert!(w.settled(&session));
    assert_eq!(w.images.lock().unwrap().get(&image_id).unwrap(), PNG);
    let kept = w.account.list_overwritten(false).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].field, "new");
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
