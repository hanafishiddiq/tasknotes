//! Batch 6, Ticket 03 against the Worker in `wrangler dev`: the Mac's
//! sign-in through a browser and its loopback port, its Device Copy kept in
//! step over HTTP and the feed socket, live updates from another client,
//! the Account's online calls, the one-time move, signing out, and two
//! Macs editing the same field while one is cut off (Ticket 07). The
//! Worker's `test/desktop.test.mjs` runs it with `TASKNOTES_TEST_URL` and a
//! fake browser (`TASKNOTES_TEST_BROWSER`) that signs a synthetic person in
//! through the fake Google; without them every test returns at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tasknotes_client::moving::{self, MoveError};
use tasknotes_client::online::Online;
use tasknotes_client::remote::{Feed, FeedMessage, HttpRemote, Remote, RemoteError};
use tasknotes_client::session::{ChangeKind, Event, OFFLINE_GRACE, Session};
use tasknotes_client::sign_in::{DeviceSession, SignIn};
use tasknotes_core::commands::{Outcome, RowsPage};
use tasknotes_core::device_copy::{DeviceCopy, PendingChange};
use tasknotes_core::task_images::AddTaskImage;
use tasknotes_core::tasks::TaskStore;

const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 7, 7,
];

fn origin() -> Option<String> {
    std::env::var("TASKNOTES_TEST_URL").ok()
}

/// Signs `person` in as the Mac app does: the fake browser opens the
/// sign-in address, goes through the fake Google and lands on the loopback
/// port. The same `person` is the same Google account.
fn sign_in(origin: &str, person: &str) -> DeviceSession {
    let browser = std::env::var("TASKNOTES_TEST_BROWSER").expect("the fake browser");
    let started = SignIn::start(origin).unwrap();
    let url = started.url.clone();
    let person = person.to_owned();
    let opened = std::thread::spawn(move || {
        let body = json!({"url": url, "person": person}).to_string();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let mut answer = agent
            .post(&browser)
            .header("Content-Type", "application/json")
            .send(body.as_bytes())
            .unwrap();
        let status = answer.status();
        let text = answer.body_mut().read_to_string().unwrap_or_default();
        assert_eq!(status, 200, "the browser: {text}");
    });
    let session = started
        .finish(Duration::from_secs(30), &AtomicBool::new(false))
        .unwrap();
    opened.join().unwrap();
    session
}

fn person(tag: &str) -> String {
    format!("{tag}-{}", uuid::Uuid::new_v4().simple())
}

type Events = Arc<Mutex<Vec<(Instant, Event)>>>;

fn session(origin: &str, signed: &DeviceSession, dir: &std::path::Path) -> (Session, Events) {
    let copy = DeviceCopy::open(&dir.join("copy.db"), &signed.account.id).unwrap();
    let remote = HttpRemote::new(origin, &signed.account.id, &signed.token);
    let events: Events = Arc::default();
    let sink = Arc::clone(&events);
    let mut session = Session::new(copy, Box::new(remote), OFFLINE_GRACE, move |event| {
        sink.lock().unwrap().push((Instant::now(), event));
    });
    session.start();
    assert!(
        eventually(Duration::from_secs(30), || !session.status().loading),
        "the copy is built"
    );
    (session, events)
}

/// The Worker reached through a cable that can be pulled: while `down`,
/// nothing goes out and nothing comes in.
struct Cable {
    remote: HttpRemote,
    down: Arc<AtomicBool>,
}

impl Cable {
    fn check(&self) -> Result<(), RemoteError> {
        if self.down.load(Ordering::SeqCst) {
            return Err(RemoteError::Unreachable("the cable is out".into()));
        }
        Ok(())
    }
}

impl Remote for Cable {
    fn send(&self, change: &PendingChange, body: Option<Vec<u8>>) -> Result<Outcome, RemoteError> {
        self.check()?;
        self.remote.send(change, body)
    }
    fn rows(
        &self,
        table: &str,
        after: Option<&Value>,
        limit: u32,
    ) -> Result<RowsPage, RemoteError> {
        self.check()?;
        self.remote.rows(table, after, limit)
    }
    fn follow(&self, after: i64) -> Result<Box<dyn Feed>, RemoteError> {
        self.check()?;
        Ok(Box::new(CableFeed {
            feed: self.remote.follow(after)?,
            down: Arc::clone(&self.down),
        }))
    }
    fn image(&self, id: &str) -> Result<Vec<u8>, RemoteError> {
        self.check()?;
        self.remote.image(id)
    }
}

struct CableFeed {
    feed: Box<dyn Feed>,
    down: Arc<AtomicBool>,
}

impl Feed for CableFeed {
    fn next(&mut self) -> Result<FeedMessage, RemoteError> {
        let message = self.feed.next();
        // What arrives while the cable is out never reaches the Mac.
        if self.down.load(Ordering::SeqCst) {
            return Err(RemoteError::Unreachable("the cable is out".into()));
        }
        message
    }
}

/// A session over a cable `down` can pull.
fn session_on_cable(
    origin: &str,
    signed: &DeviceSession,
    dir: &std::path::Path,
    down: &Arc<AtomicBool>,
) -> (Session, Events) {
    let copy = DeviceCopy::open(&dir.join("copy.db"), &signed.account.id).unwrap();
    let remote = Cable {
        remote: HttpRemote::new(origin, &signed.account.id, &signed.token),
        down: Arc::clone(down),
    };
    let events: Events = Arc::default();
    let sink = Arc::clone(&events);
    let mut session = Session::new(copy, Box::new(remote), OFFLINE_GRACE, move |event| {
        sink.lock().unwrap().push((Instant::now(), event));
    });
    session.start();
    assert!(
        eventually(Duration::from_secs(30), || !session.status().loading),
        "the copy is built"
    );
    (session, events)
}

fn eventually(limit: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if ready() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    ready()
}

/// A change made by another client of the Account (the website, another
/// device): straight to `/commands` with its own session.
fn elsewhere(origin: &str, signed: &DeviceSession, command: &str, args: Value) -> Value {
    let body = json!({
        "command": command,
        "args": args,
        "read_revision": 0,
        "client_change_id": uuid::Uuid::new_v4().to_string(),
    })
    .to_string();
    let mut response = ureq::post(&format!("{origin}/v1/db/{}/commands", signed.account.id))
        .header("Authorization", &format!("Bearer {}", signed.token))
        .header("Content-Type", "application/json")
        .send(body.as_bytes())
        .unwrap();
    let outcome: Value = response.body_mut().read_json().unwrap();
    assert_eq!(outcome["ok"], true, "{outcome}");
    outcome["result"].clone()
}

/// Ticket 07 end to end: two Macs of one person; one is cut off and
/// renames a Task, the other renames it a moment later. Back online, the
/// rename made later by the clock stands, the other is kept as an
/// Overwritten Version, and both Macs list it.
#[test]
fn two_macs_edit_one_title_apart_and_the_later_one_stands() {
    let Some(origin) = origin() else { return };
    let who = person("offline");
    let first = sign_in(&origin, &who);
    let second = sign_in(&origin, &who);
    assert_eq!(first.account.id, second.account.id);
    let (dir_a, dir_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let up = Arc::new(AtomicBool::new(false));
    let down = Arc::new(AtomicBool::new(false));
    let (a, _) = session_on_cable(&origin, &first, dir_a.path(), &up);
    let (b, b_events) = session_on_cable(&origin, &second, dir_b.path(), &down);
    let task = a
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Book the hotel", "description": ""}),
        )
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    assert!(eventually(Duration::from_secs(10), || b
        .store()
        .get_task(&id)
        .unwrap()
        .is_some()));

    // B is cut off and renames it; A renames it a little later, online.
    down.store(true, Ordering::SeqCst);
    let read = b.store().get_task(&id).unwrap().unwrap();
    b.change(
        ChangeKind::Edit,
        "update_task",
        json!({"id": id, "title": "Book the hotel (B, offline)", "description": "", "expectedRevision": read.revision}),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let read = a.store().get_task(&id).unwrap().unwrap();
    a.change(
        ChangeKind::Edit,
        "update_task",
        json!({"id": id, "title": "Book the hotel (A)", "description": "", "expectedRevision": read.revision}),
    )
    .unwrap();
    assert!(eventually(Duration::from_secs(10), || a.status().pending == 0));

    // B is back: its rename arrives last but was made first.
    down.store(false, Ordering::SeqCst);
    let settled = |s: &Session| {
        s.status().pending == 0
            && s.store().list_overwritten(false).unwrap().len() == 1
            && s.store().get_task(&id).unwrap().unwrap().title == "Book the hotel (A)"
    };
    assert!(
        eventually(Duration::from_secs(90), || settled(&b)),
        "B settled"
    );
    assert!(
        eventually(Duration::from_secs(10), || settled(&a)),
        "A settled"
    );
    for copy in [&a, &b] {
        let kept = copy.store().list_overwritten(false).unwrap();
        assert_eq!(kept[0].field, "title");
        assert_eq!(kept[0].value["title"], "Book the hotel (B, offline)");
        assert_eq!(kept[0].item_title.as_deref(), Some("Book the hotel (A)"));
    }
    assert!(
        b_events
            .lock()
            .unwrap()
            .iter()
            .any(|(_, e)| *e == Event::Overwritten(1)),
        "B is told once"
    );
    a.close();
    b.close();
}

#[test]
fn the_mac_signs_in_through_the_browser_and_manages_its_account() {
    let Some(origin) = origin() else { return };
    let who = person("mac");
    let signed = sign_in(&origin, &who);
    assert!(signed.token.starts_with("tns_"));
    let online = Online::new(&origin, &signed.account.id, &signed.token);
    assert_eq!(online.me().unwrap().email, signed.account.email);

    let renamed = online.set_display_name("Synthetic River").unwrap();
    assert_eq!(renamed.display_name, "Synthetic River");

    // Agent Keys: shown once, listed without their secret, revoked.
    let made = online.create_key("Synthetic laptop agent").unwrap();
    assert!(made.secret.starts_with("tnk_"));
    let listed = online.keys().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Synthetic laptop agent");
    assert_eq!(listed[0].last_used_at, None);
    online.revoke_key(&made.key.id).unwrap();
    assert!(online.keys().unwrap().is_empty());

    // The Mac's time zone reaches the Directory.
    let dir = tempfile::tempdir().unwrap();
    let (session, _) = session(&origin, &signed, dir.path());
    let settings = session.store().account_settings().unwrap();
    session
        .change(
            ChangeKind::Edit,
            "set_time_zone",
            json!({"timeZone": "Asia/Jakarta", "expectedRevision": settings.revision}),
        )
        .unwrap();
    assert!(eventually(Duration::from_secs(10), || {
        online.me().unwrap().time_zone.as_deref() == Some("Asia/Jakarta")
    }));

    // Snapshots: a Manual one, listed and readable.
    let taken = online.take_snapshot().unwrap();
    assert!(online.snapshots().unwrap().iter().any(|s| s.id == taken.id));
    let kept = online.snapshot(&taken.id).unwrap();
    assert!(kept.tables.iter().any(|t| t.name == "tasks"));

    // Signing out ends the session online; the copy hears it too.
    session.close();
    online.sign_out().unwrap();
    assert!(matches!(online.me(), Err(RemoteError::SignedOut)));
}

#[test]
fn the_copy_follows_the_account_and_another_clients_change_shows_within_a_second() {
    let Some(origin) = origin() else { return };
    let who = person("live");
    let mac = sign_in(&origin, &who);
    let website = sign_in(&origin, &who);
    assert_eq!(mac.account.id, website.account.id);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = session(&origin, &mac, dir.path());

    // The Mac's own change is on screen at once and reaches the Account.
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Synthetic from the Mac", "description": ""}),
        )
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    assert_eq!(
        session.store().get_task(&id).unwrap().unwrap().title,
        "Synthetic from the Mac"
    );
    assert!(eventually(Duration::from_secs(10), || session
        .status()
        .pending
        == 0));
    let remote = HttpRemote::new(&origin, &mac.account.id, &mac.token);
    let page = tasknotes_client::remote::Remote::rows(&remote, "tasks", None, 50).unwrap();
    assert!(
        page.rows
            .iter()
            .any(|row| row.row.as_ref().is_some_and(|r| r["id"] == id.as_str()))
    );

    // An image keeps its bytes, online too.
    let image_id = uuid::Uuid::new_v4().to_string();
    session
        .add_image(
            &image_id,
            AddTaskImage {
                task_id: id.clone(),
                media_type: "image/png".into(),
                bytes: PNG.to_vec(),
            },
        )
        .unwrap();
    assert!(eventually(Duration::from_secs(10), || session
        .status()
        .pending
        == 0));
    assert_eq!(
        tasknotes_client::remote::Remote::image(&remote, &image_id).unwrap(),
        PNG
    );

    // Live: 50 changes from the website, each timed until the Mac has it.
    let mut took = Vec::new();
    for n in 0..50 {
        let title = format!("Synthetic live {n}");
        let sent = Instant::now();
        let made = elsewhere(
            &origin,
            &website,
            "create_task",
            json!({"title": title, "description": ""}),
        );
        let made_id = made["id"].as_str().unwrap().to_owned();
        assert!(
            eventually(Duration::from_secs(5), || {
                session.store().get_task(&made_id).unwrap().is_some()
            }),
            "change {n} arrived"
        );
        took.push(sent.elapsed());
    }
    took.sort();
    let p95 = took[(took.len() * 95).div_ceil(100) - 1];
    let p50 = took[took.len() / 2];
    println!(
        "LIVE-UPDATE p50={}ms p95={}ms max={}ms over {} trials",
        p50.as_millis(),
        p95.as_millis(),
        took.last().unwrap().as_millis(),
        took.len()
    );
    assert!(p95 < Duration::from_secs(1), "p95 {p95:?}");
    assert!(
        events
            .lock()
            .unwrap()
            .iter()
            .any(|(_, e)| matches!(e, Event::Applied(_))),
        "the window is told"
    );
    session.close();
}

#[test]
fn a_restore_from_the_mac_keeps_a_pre_restore_snapshot_and_every_copy_rebuilds() {
    let Some(origin) = origin() else { return };
    let mac = sign_in(&origin, &person("restore"));
    let online = Online::new(&origin, &mac.account.id, &mac.token);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = session(&origin, &mac, dir.path());
    let other = tempfile::tempdir().unwrap();
    let (laptop, laptop_events) = self::session(&origin, &mac, other.path());
    let task = session
        .change(
            ChangeKind::Edit,
            "create_task",
            json!({"title": "Synthetic before", "description": ""}),
        )
        .unwrap();
    assert!(eventually(Duration::from_secs(20), || session
        .status()
        .pending
        == 0));
    let taken = online.take_snapshot().unwrap();
    session
        .change(
            ChangeKind::Edit,
            "update_task",
            json!({"id": task["id"], "title": "Synthetic after", "description": "",
                   "expectedRevision": task["revision"]}),
        )
        .unwrap();
    assert!(eventually(Duration::from_secs(20), || session
        .status()
        .pending
        == 0));

    // Listed newest first by the caller, each with its size.
    let listed = online.snapshots().unwrap();
    assert!(
        listed.iter().all(|s| s.size_bytes.is_some_and(|n| n > 0)),
        "{listed:?}"
    );

    let rebuilt = |heard: &Events| {
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| *e == Event::Rebuilt)
            .count()
    };
    let built_before = [rebuilt(&events), rebuilt(&laptop_events)];
    let pre = online.restore(&taken.id).unwrap();
    assert_eq!(pre.kind, tasknotes_core::snapshot::SnapshotKind::PreRestore);
    assert!(online.snapshots().unwrap().iter().any(|s| s.id == pre.id));
    let id = task["id"].as_str().unwrap().to_owned();
    // This Mac's copy and the other one both rebuild through the resync.
    for ((copy, heard), before) in [(&session, &events), (&laptop, &laptop_events)]
        .into_iter()
        .zip(built_before)
    {
        assert!(
            eventually(Duration::from_secs(20), || {
                rebuilt(heard) > before
                    && copy
                        .store()
                        .get_task(&id)
                        .unwrap()
                        .is_some_and(|t| t.title == "Synthetic before")
            }),
            "the copy rebuilt"
        );
    }
    laptop.close();
    session.close();
}

#[test]
fn a_copy_built_again_from_the_account_matches_it() {
    let Some(origin) = origin() else { return };
    let mac = sign_in(&origin, &person("rebuild"));
    let first = tempfile::tempdir().unwrap();
    let (session, _) = session(&origin, &mac, first.path());
    let list = session
        .change(
            ChangeKind::Edit,
            "create_list",
            json!({"name": "Synthetic Home"}),
        )
        .unwrap();
    for n in 0..30 {
        session
            .change(
                ChangeKind::Edit,
                "create_task",
                json!({"title": format!("Synthetic {n}"), "description": "", "listIds": [list["id"]]}),
            )
            .unwrap();
    }
    assert!(eventually(Duration::from_secs(20), || session
        .status()
        .pending
        == 0));
    let mine = session.store().take_snapshot().unwrap();
    session.close();

    // A second Mac (or this one after signing in again) builds its copy.
    let second = tempfile::tempdir().unwrap();
    let (again, _) = self::session(&origin, &mac, second.path());
    assert!(eventually(Duration::from_secs(10), || {
        again.store().take_snapshot().unwrap().tables == mine.tables
    }));
    again.close();
}

#[test]
fn the_data_from_before_accounts_moves_once_into_an_empty_account() {
    let Some(origin) = origin() else { return };
    let mac = tempfile::tempdir().unwrap();
    let old = mac.path().join("tasknotes.db");
    {
        let store = TaskStore::open(&old).unwrap();
        let task = store
            .run_command(tasknotes_core::commands::Envelope {
                command: "create_task".into(),
                args: json!({"title": "Synthetic old task", "description": ""}),
                read_revision: 0,
                client_change_id: "old-1".into(),
                ..Default::default()
            })
            .unwrap()
            .result
            .unwrap();
        store
            .add_task_image(AddTaskImage {
                task_id: task["id"].as_str().unwrap().into(),
                media_type: "image/png".into(),
                bytes: PNG.to_vec(),
            })
            .unwrap();
    }
    let signed = sign_in(&origin, &person("move"));
    let online = Online::new(&origin, &signed.account.id, &signed.token);
    let prepared = moving::prepare(&old, 1_765_500_000_000).unwrap();
    let report = moving::send(&prepared, &online, &signed.account.id, 1_765_500_001_000).unwrap();
    assert!(report.matches(), "{report:?}");
    assert_eq!(report.after["tasks"], 1);
    assert_eq!(report.after[moving::IMAGES], 1);
    let image = &prepared.snapshot.images[0];
    let remote = HttpRemote::new(&origin, &signed.account.id, &signed.token);
    assert_eq!(
        tasknotes_client::remote::Remote::image(&remote, &image.id).unwrap(),
        PNG
    );
    println!(
        "MOVE-COUNTS {}",
        serde_json::to_string(&report.after).unwrap()
    );

    // The Account holds something now: a second move is refused.
    let again = moving::prepare(&old, 1_765_500_002_000).unwrap();
    assert!(matches!(
        moving::send(&again, &online, &signed.account.id, 1_765_500_003_000),
        Err(MoveError::AccountNotEmpty)
    ));
}

/// The owner's dry run of the move (ADR 0020): the database named by
/// `TASKNOTES_DRY_RUN_DB`, a copy of a real one kept outside the repository,
/// moves into a fresh synthetic Account in `wrangler dev`. It checks every
/// row and image, that a Mac signed in to it builds the same copy, that the
/// file is never written, and that a second move is refused. It prints
/// counts and digests only, never content. Run through `desktop.test.mjs`.
#[test]
#[ignore = "the owner's dry run: desktop.test.mjs with TASKNOTES_DRY_RUN_DB"]
fn a_dry_run_of_the_move() {
    let origin = origin().expect("TASKNOTES_TEST_URL");
    let old = std::path::PathBuf::from(
        std::env::var("TASKNOTES_DRY_RUN_DB").expect("TASKNOTES_DRY_RUN_DB"),
    );
    let digest = |path: &std::path::Path| {
        tasknotes_core::task_images::sha256_hex(&std::fs::read(path).unwrap())
    };
    let untouched = digest(&old);
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    };

    let signed = sign_in(&origin, &person("dry-run"));
    let online = Online::new(&origin, &signed.account.id, &signed.token);
    let started = Instant::now();
    let prepared = moving::prepare(&old, now()).unwrap();
    let prepared_in = started.elapsed();
    let report = moving::send(&prepared, &online, &signed.account.id, now()).unwrap();
    let moved_in = started.elapsed();
    assert!(report.matches(), "{report:?}");
    assert_eq!(report.before, report.after);

    // Every row as it was, not replayed.
    let taken = online.take_snapshot().unwrap();
    let theirs = online.snapshot(&taken.id).unwrap();
    for (mine, account) in prepared.snapshot.tables.iter().zip(&theirs.tables) {
        assert_eq!(mine.name, account.name);
        assert!(mine == account, "the table {} differs", mine.name);
    }
    assert_eq!(prepared.snapshot.tables.len(), theirs.tables.len());
    assert_eq!(theirs.images, prepared.snapshot.images);
    // Every image's bytes, read back from the Account.
    let remote = HttpRemote::new(&origin, &signed.account.id, &signed.token);
    for image in &prepared.snapshot.images {
        let bytes = tasknotes_client::remote::Remote::image(&remote, &image.id).unwrap();
        assert_eq!(
            tasknotes_core::task_images::sha256_hex(&bytes),
            image.sha256
        );
    }
    // A Mac signed in to the Account builds the same copy.
    let mac = tempfile::tempdir().unwrap();
    let (copy, _) = session(&origin, &signed, mac.path());
    assert!(eventually(Duration::from_secs(30), || {
        copy.store().take_snapshot().unwrap().tables == theirs.tables
    }));
    copy.close();

    // The file named is never written, and the move is not made twice.
    let again = moving::prepare(&old, now()).unwrap();
    assert!(matches!(
        moving::send(&again, &online, &signed.account.id, now()),
        Err(MoveError::AccountNotEmpty)
    ));
    assert_eq!(digest(&old), untouched);
    println!(
        "DRY-RUN-COUNTS {}",
        serde_json::to_string(&report.after).unwrap()
    );
    println!(
        "DRY-RUN-TIMES prepare {} ms, move {} ms; schema {} -> {}; source sha256 unchanged {}",
        prepared_in.as_millis(),
        (moved_in - prepared_in).as_millis(),
        prepared.snapshot.schema_version,
        theirs.schema_version,
        &untouched[..12]
    );
}
