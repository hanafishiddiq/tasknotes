//! Batch 6, Ticket 04: the engine the Mac and the website share, stepped by
//! hand against an Account in-process, for what a browser adds: a screen
//! filled while the Account is still arriving, a build that goes on after
//! the network blinks, and a copy that goes with its page. Everything the
//! two have in common is tested through the Mac's driver (`session.rs`).
//! Synthetic data only.

mod support;
use support::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tasknotes_client::engine::{ChangeError, Engine, Event, Follow, Then};
use tasknotes_client::remote::{FeedMessage, Remote, RemoteError};
use tasknotes_client::wire;
use tasknotes_core::commands::FeedRead;
use tasknotes_core::device_copy::DeviceCopy;
use tasknotes_core::tasks::TaskQuery;

struct Step {
    _dir: tempfile::TempDir,
    engine: Engine,
    remote: LocalRemote,
    network: Network,
    events: Arc<Mutex<Vec<Event>>>,
}

fn step(tasks: usize, kept: bool, grace: Duration) -> Step {
    let dir = tempfile::tempdir().unwrap();
    let account = account(&dir.path().join("account.db"));
    for n in 0..tasks {
        account
            .run_command(tasknotes_core::commands::Envelope {
                command: "create_task".into(),
                args: json!({"title": format!("Synthetic {n}"), "description": ""}),
                client_change_id: format!("other:{n}"),
                ..Default::default()
            })
            .unwrap();
    }
    let network = Network::default();
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let heard = Arc::clone(&events);
    let copy = DeviceCopy::open(&dir.path().join("copy.db"), ACCOUNT).unwrap();
    Step {
        engine: Engine::new(copy, kept, grace, move |event| {
            heard.lock().unwrap().push(event);
        }),
        remote: LocalRemote::new(account, network.clone()),
        network,
        events,
        _dir: dir,
    }
}

impl Step {
    /// Reads pages until the copy is built, at most `pages`; how many were read.
    fn build(&self, pages: usize) -> Result<usize, RemoteError> {
        for n in 0..pages {
            match self.engine.follow()? {
                Follow::Rows {
                    table,
                    after,
                    limit,
                } => {
                    let page = self.remote.rows(table, after.as_ref(), limit)?;
                    self.engine.rows(&page)?;
                }
                Follow::Feed { .. } => return Ok(n),
            }
        }
        Ok(pages)
    }

    fn shown(&self) -> usize {
        self.engine
            .store()
            .query_tasks(&TaskQuery::default(), 100, None)
            .unwrap()
            .items
            .len()
    }

    fn change(&self) -> Result<Value, ChangeError> {
        self.engine.change(
            "create_task",
            json!({"title": "Synthetic, made here", "description": ""}),
        )
    }
}

#[test]
fn the_first_tasks_show_before_the_account_has_all_arrived() {
    let step = step(3, true, Duration::from_secs(30));
    while !step
        .events
        .lock()
        .unwrap()
        .contains(&Event::Filling("tasks"))
    {
        assert!(step.engine.status().loading);
        step.build(1).unwrap();
    }
    assert!(step.engine.status().loading, "still arriving");
    // Settings and Lists come first; go on to the Tasks.
    while step.shown() == 0 {
        step.build(1).unwrap();
        assert!(step.engine.status().loading, "the Tasks show while loading");
    }
    assert_eq!(step.shown(), 3);
    assert!(matches!(step.change(), Err(ChangeError::Loading)));
    step.build(100).unwrap();
    assert!(!step.engine.status().loading);
    assert_eq!(
        step.events.lock().unwrap().last().map(is_status),
        Some(true)
    );
    step.change().unwrap();
}

fn is_status(event: &Event) -> bool {
    matches!(event, Event::Status(_))
}

#[test]
fn a_build_cut_off_goes_on_where_it_stopped() {
    let step = step(3, true, Duration::from_secs(30));
    step.build(8).unwrap();
    step.network.cut();
    let error = step.build(1).unwrap_err();
    assert!(matches!(step.engine.ended(Err(error)), Then::Pause(_)));
    assert_eq!(step.shown(), 3, "what arrived stays on screen");
    step.network.restore();
    let rest = step.build(100).unwrap();
    assert!(rest + 8 < 2 * tasknotes_core::commands::fed_tables().len());
    assert!(!step.engine.status().loading);
}

#[test]
fn a_copy_that_goes_with_its_page_is_read_only_offline() {
    let step = step(1, false, Duration::ZERO);
    step.build(100).unwrap();
    step.engine.following();
    step.engine.heard(FeedMessage::CaughtUp(0)).unwrap();
    assert!(!step.engine.status().offline);
    assert!(!step.engine.status().kept);
    step.change().unwrap();
    step.engine
        .ended(Err(RemoteError::Unreachable("cut".into())));
    assert!(step.engine.status().offline);
    assert!(matches!(step.change(), Err(ChangeError::ReadOnly)));
    assert_eq!(step.engine.status().pending, 1, "what waits still waits");
}

#[test]
fn an_absence_is_applied_in_large_steps_and_live_changes_at_once() {
    let step = step(0, true, Duration::from_secs(30));
    step.build(100).unwrap();
    let account = &step.remote.account;
    let entry = |n: i64| {
        account
            .run_command(tasknotes_core::commands::Envelope {
                command: "create_task".into(),
                args: json!({"title": format!("Synthetic {n}"), "description": ""}),
                client_change_id: format!("other:{n}"),
                ..Default::default()
            })
            .unwrap();
        let last = account.feed_last_seq().unwrap();
        match account.feed_after(last - 1, 1).unwrap() {
            FeedRead::Entries { mut entries, .. } => entries.remove(0),
            other => panic!("{other:?}"),
        }
    };
    let applied = || {
        let events = step.events.lock().unwrap();
        events
            .iter()
            .filter(|e| matches!(e, Event::Applied(_)))
            .count()
    };
    step.engine.following();
    for n in 0..5 {
        step.engine.heard(FeedMessage::Entry(entry(n))).unwrap();
    }
    assert_eq!(applied(), 0, "still catching up");
    step.engine.heard(FeedMessage::CaughtUp(5)).unwrap();
    assert_eq!((applied(), step.shown()), (1, 5));
    step.engine.heard(FeedMessage::Entry(entry(5))).unwrap();
    assert_eq!((applied(), step.shown()), (2, 6));
}

#[test]
fn another_accounts_session_drops_no_change() {
    let step = step(1, true, Duration::ZERO);
    step.build(usize::MAX).unwrap();
    step.change().unwrap();
    // Someone else signed in to this browser since: the Worker says whose
    // database it is not, and the change waits for its own Account.
    let answer = wire::outcome(&wire::Reply {
        status: 404,
        retry_after: None,
        body: br#"{"ok":false,"error":{"code":"other_account","message":"No such database"}}"#
            .to_vec(),
    });
    let outgoing = step.engine.outgoing().unwrap();
    assert_eq!(step.engine.sent(&outgoing, answer), Then::Stop);
    assert_eq!(step.engine.copy().pending().unwrap().len(), 1);
    assert!(step.events.lock().unwrap().contains(&Event::SignedOut));
}
