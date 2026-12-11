//! Batch 6, Ticket 03: a Device Copy (ADR 0016). Every test has an Account
//! (a file running commands, as its Durable Object does) and a copy that
//! follows it the way the Mac app does: commands sent in order, answers
//! taken, feed entries applied. In the end the copy must hold exactly the
//! Account's rows. Synthetic data only.
//!
//! File only: a Device Copy is a file on a device (the website's is
//! Ticket 04's).
#![cfg(not(target_arch = "wasm32"))]

mod support;
use support::*;

use serde_json::{Value, json};
use tasknotes_core::commands::{Envelope, FeedRead, Outcome, fed_tables};
use tasknotes_core::device_copy::{Answered, DeviceCopy};
use tasknotes_core::task_images::{AddTaskImage, StoredImage};
use tasknotes_core::tasks::{TaskError, TaskQuery, TaskStore};

const ACCOUNT: &str = "acct-synthetic-1";
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];

struct World {
    _account_dir: TestDb,
    _copy_dir: TestDb,
    copy_path: std::path::PathBuf,
    /// The Account, as the Mac's commands reach it.
    account: TaskStore,
    /// Another client of the same Account (the website, another device).
    other: TaskStore,
    copy: DeviceCopy,
}

fn world() -> World {
    let account_dir = TestDb::new();
    let copy_dir = TestDb::new();
    let account = open(&account_dir).unwrap().acting_account(ACCOUNT).unwrap();
    let other = open_as(&account_dir, Interface::Web)
        .unwrap()
        .acting_account(ACCOUNT)
        .unwrap();
    let copy_path = copy_dir.path();
    let copy = DeviceCopy::open(&copy_path, ACCOUNT).unwrap();
    let world = World {
        _account_dir: account_dir,
        _copy_dir: copy_dir,
        copy_path,
        account,
        other,
        copy,
    };
    rebuild(&world.copy, &world.account, false);
    world
}

/// Builds the copy from the Account's rows, page by page; `restored` when
/// the Account was restored meanwhile.
fn rebuild(copy: &DeviceCopy, account: &TaskStore, restored: bool) {
    copy.begin_rebuild(restored).unwrap();
    let mut first = None;
    for table in fed_tables() {
        let mut after: Option<Value> = None;
        loop {
            let page = account.rows_page(table, after.as_ref(), 2).unwrap();
            first.get_or_insert(page.last_seq);
            copy.load_rows(&page).unwrap();
            match page.next_after.clone() {
                Some(next) => after = Some(next),
                None => break,
            }
        }
    }
    copy.finish_rebuild(first.unwrap()).unwrap();
    pump(copy, account);
}

/// Applies every feed entry the copy has not seen.
fn pump(copy: &DeviceCopy, account: &TaskStore) -> tasknotes_core::device_copy::Applied {
    match account.feed_after(copy.last_seq().unwrap(), 500).unwrap() {
        FeedRead::Entries { entries, .. } => copy.apply_feed(&entries).unwrap(),
        FeedRead::Resync { .. } => panic!("the copy fell behind"),
    }
}

/// Sends the oldest unanswered change and returns the Account's outcome,
/// without giving it to the copy.
fn send(copy: &DeviceCopy, account: &TaskStore) -> Outcome {
    let change = copy.unanswered().unwrap().remove(0);
    if change.is_image() {
        let bytes = copy.image_bytes(&change.client_change_id).unwrap();
        let args = &change.args;
        let image = StoredImage::of(
            args["id"].as_str().unwrap(),
            args["taskId"].as_str().unwrap(),
            args["mediaType"].as_str().unwrap(),
            &bytes,
        )
        .unwrap();
        return account
            .run_stored_image(image, change.read_revision, change.client_change_id)
            .unwrap();
    }
    account.run_command(change.envelope()).unwrap()
}

fn send_and_answer(copy: &DeviceCopy, account: &TaskStore) -> Answered {
    let outcome = send(copy, account);
    copy.answered(&outcome).unwrap()
}

/// Another client's change, made on the Account directly.
fn elsewhere(store: &TaskStore, command: &str, args: Value) -> Value {
    let id = format!("elsewhere:{}", uuid_like(command, &args));
    let read = store.feed_last_seq().unwrap();
    let outcome = store
        .run_command(Envelope {
            command: command.into(),
            args,
            read_revision: read,
            client_change_id: id,
            ..Default::default()
        })
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

fn uuid_like(command: &str, args: &Value) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "{command}-{}-{}",
        N.fetch_add(1, Ordering::Relaxed),
        args.to_string().len()
    )
}

fn local(copy: &DeviceCopy, command: &str, args: Value) -> Value {
    copy.apply_local(command, args).unwrap().answer.unwrap()
}

/// The copy holds exactly the Account's rows: every table a Snapshot has.
fn assert_same(copy: &DeviceCopy, account: &TaskStore) {
    let mine = copy.store().take_snapshot().unwrap();
    let theirs = account.take_snapshot().unwrap();
    for (a, b) in mine.tables.iter().zip(&theirs.tables) {
        assert_eq!(a.rows, b.rows, "table {} differs", a.name);
    }
    assert_eq!(mine.images, theirs.images);
}

fn title(store: &TaskStore, id: &str) -> String {
    store.get_task(id).unwrap().unwrap().title
}

/// Two top-level Lists, A and B, on the Account and in the copy. A stale
/// edit is no longer refused (ADR 0021 decides it by the clock), so these
/// tests reach a refusal the Account still gives: the copy moves A into B
/// while elsewhere B was moved into A, which would make a loop.
fn two_lists(w: &World) -> (Value, Value) {
    let a = elsewhere(&w.other, "create_list", json!({"name": "Alpha"}));
    let b = elsewhere(&w.other, "create_list", json!({"name": "Beta"}));
    pump(&w.copy, &w.account);
    (a, b)
}

fn parent(store: &TaskStore, list: &Value) -> Option<String> {
    store
        .list_lists(100, None, false)
        .unwrap()
        .items
        .into_iter()
        .find(|l| l.id == list["id"].as_str().unwrap())
        .unwrap()
        .parent_id
}

#[test]
fn a_change_shows_at_once_and_the_account_keeps_the_same_ids() {
    let w = world();
    assert_same(&w.copy, &w.account);
    let task = local(
        &w.copy,
        "create_task",
        json!({"title": "Plan review", "description": ""}),
    );
    let id = task["id"].as_str().unwrap();
    // On screen at once; the Account has nothing yet.
    assert_eq!(title(w.copy.store(), id), "Plan review");
    assert!(w.account.get_task(id).unwrap().is_none());
    assert_eq!(w.copy.pending().unwrap().len(), 1);
    // Confirmed: kept until its feed entry arrives, then settled.
    assert_eq!(send_and_answer(&w.copy, &w.account), Answered::Kept);
    assert_eq!(w.copy.pending().unwrap()[0].confirmed_seq, Some(1));
    assert!(w.copy.unanswered().unwrap().is_empty());
    let applied = pump(&w.copy, &w.account);
    assert!(
        !applied.outside,
        "the device's own change is not someone else's"
    );
    assert!(w.copy.pending().unwrap().is_empty());
    // The Account made the Task under the same id, so later changes name it.
    assert_eq!(title(&w.account, id), "Plan review");
    let changed = local(
        &w.copy,
        "change_task",
        json!({"id": id, "expectedRevision": task["revision"], "priority": "high"}),
    );
    assert_eq!(changed["priority"], "high");
    send_and_answer(&w.copy, &w.account);
    pump(&w.copy, &w.account);
    assert_same(&w.copy, &w.account);
}

#[test]
fn feed_rows_apply_as_data_and_pending_changes_replay_on_top() {
    let w = world();
    let task = elsewhere(
        &w.other,
        "create_task",
        json!({"title": "Draft", "description": ""}),
    );
    let id = task["id"].as_str().unwrap();
    let list = local(&w.copy, "create_list", json!({"name": "Errands"}));
    let applied = pump(&w.copy, &w.account);
    assert!(applied.outside);
    assert_eq!(applied.created_tasks, vec![id.to_owned()]);
    // The remote Task arrived, and the device's List still shows above it.
    assert_eq!(title(w.copy.store(), id), "Draft");
    let lists = w.copy.store().list_lists(100, None, false).unwrap();
    assert!(
        lists
            .items
            .iter()
            .any(|l| l.id == list["id"].as_str().unwrap())
    );
    send_and_answer(&w.copy, &w.account);
    pump(&w.copy, &w.account);
    assert_same(&w.copy, &w.account);
}

#[test]
fn a_remote_edit_arriving_before_the_devices_confirmation() {
    let w = world();
    let (a, b) = two_lists(&w);
    // The device moves A into B and makes a List; meanwhile the website
    // moved B into A first.
    local(
        &w.copy,
        "move_list",
        json!({"id": a["id"], "expectedRevision": a["revision"], "parentId": b["id"]}),
    );
    local(&w.copy, "create_list", json!({"name": "Errands"}));
    elsewhere(
        &w.other,
        "move_list",
        json!({"id": b["id"], "expectedRevision": b["revision"], "parentId": a["id"]}),
    );
    pump(&w.copy, &w.account);
    // The remote edit is shown; the device's own move, which no longer
    // fits, waits invisibly for the Account's answer.
    assert_eq!(
        parent(w.copy.store(), &b),
        a["id"].as_str().map(str::to_owned)
    );
    assert_eq!(parent(w.copy.store(), &a), None);
    assert_eq!(w.copy.unanswered().unwrap().len(), 2);
    match send_and_answer(&w.copy, &w.account) {
        Answered::Refused {
            command, refusal, ..
        } => {
            assert_eq!(command, "move_list");
            assert_eq!(refusal.code, "invalid_input");
        }
        kept => panic!("expected a refusal, got {kept:?}"),
    }
    assert_eq!(send_and_answer(&w.copy, &w.account), Answered::Kept);
    pump(&w.copy, &w.account);
    assert_eq!(parent(w.copy.store(), &a), None);
    assert_same(&w.copy, &w.account);
}

#[test]
fn a_remote_edit_before_the_confirmation_of_a_change_that_still_applies() {
    let w = world();
    let task = elsewhere(
        &w.other,
        "create_task",
        json!({"title": "Draft", "description": ""}),
    );
    let id = task["id"].as_str().unwrap();
    pump(&w.copy, &w.account);
    // Priority does not depend on the title's revision race here: the
    // device's change is sent with the revision the remote edit left.
    let renamed = elsewhere(
        &w.other,
        "update_task",
        json!({"id": id, "title": "Theirs", "description": "", "expectedRevision": task["revision"]}),
    );
    local(&w.copy, "create_list", json!({"name": "Errands"}));
    // The device's answer arrives after the feed entry of its own change.
    let outcome = send(&w.copy, &w.account);
    pump(&w.copy, &w.account);
    assert!(w.copy.pending().unwrap().is_empty(), "the feed settled it");
    assert_eq!(w.copy.answered(&outcome).unwrap(), Answered::Kept);
    assert_eq!(title(w.copy.store(), id), "Theirs");
    assert_eq!(renamed["title"], "Theirs");
    assert_same(&w.copy, &w.account);
}

#[test]
fn a_refused_change_under_another_pending_one() {
    let w = world();
    let (a, b) = two_lists(&w);
    let list = elsewhere(&w.other, "create_list", json!({"name": "Home"}));
    pump(&w.copy, &w.account);
    // Two changes wait; the website moves B into A first, so the first is
    // refused while the second, on top of it, stands.
    local(
        &w.copy,
        "move_list",
        json!({"id": a["id"], "expectedRevision": a["revision"], "parentId": b["id"]}),
    );
    local(
        &w.copy,
        "rename_list",
        json!({"id": list["id"], "expectedRevision": list["revision"], "name": "House"}),
    );
    elsewhere(
        &w.other,
        "move_list",
        json!({"id": b["id"], "expectedRevision": b["revision"], "parentId": a["id"]}),
    );
    match send_and_answer(&w.copy, &w.account) {
        Answered::Refused { refusal, .. } => assert_eq!(refusal.code, "invalid_input"),
        kept => panic!("expected a refusal, got {kept:?}"),
    }
    // Taken out of the copy at once; the rename still shows.
    assert_eq!(parent(w.copy.store(), &a), None);
    let lists = w.copy.store().list_lists(100, None, false).unwrap();
    assert!(lists.items.iter().any(|l| l.name == "House"));
    assert_eq!(send_and_answer(&w.copy, &w.account), Answered::Kept);
    pump(&w.copy, &w.account);
    assert_same(&w.copy, &w.account);
}

#[test]
fn a_reconnect_mid_sequence_sends_the_rest_once() {
    let w = world();
    let task = local(
        &w.copy,
        "create_task",
        json!({"title": "Packing", "description": ""}),
    );
    let id = task["id"].as_str().unwrap().to_owned();
    local(
        &w.copy,
        "record_progress",
        json!({"id": id, "expectedRevision": task["revision"], "progress": 40, "note": "half"}),
    );
    local(&w.copy, "create_list", json!({"name": "Trip"}));
    send_and_answer(&w.copy, &w.account);
    // The second change reaches the Account, but its answer is lost with
    // the connection.
    let lost = send(&w.copy, &w.account);
    assert!(lost.ok);
    // Reconnected: everything unanswered is sent again, in order. The
    // Account answers the repeat from its first result.
    let again = send(&w.copy, &w.account);
    assert!(again.replayed);
    assert_eq!(w.copy.answered(&again).unwrap(), Answered::Kept);
    assert_eq!(send_and_answer(&w.copy, &w.account), Answered::Kept);
    assert!(w.copy.unanswered().unwrap().is_empty());
    // The feed resumes from the copy's last sequence.
    pump(&w.copy, &w.account);
    assert!(w.copy.pending().unwrap().is_empty());
    let history = w.account.list_progress_entries(&id, 20, None).unwrap();
    assert_eq!(history.items.len(), 1, "applied once");
    assert_same(&w.copy, &w.account);
}

#[test]
fn a_resync_keeps_pending_changes_and_replays_them_on_the_new_rows() {
    let w = world();
    elsewhere(
        &w.other,
        "create_task",
        json!({"title": "Kept", "description": ""}),
    );
    pump(&w.copy, &w.account);
    local(
        &w.copy,
        "create_task",
        json!({"title": "Typed on a long trip", "description": ""}),
    );
    // ADR 0021: a copy that fell behind rebuilds and still sends what waits.
    rebuild(&w.copy, &w.account, false);
    assert_eq!(w.copy.pending().unwrap().len(), 1);
    let titles = |store: &TaskStore| -> Vec<String> {
        let mut titles: Vec<String> = store
            .query_tasks(&TaskQuery::default(), 50, None)
            .unwrap()
            .items
            .into_iter()
            .map(|t| t.title)
            .collect();
        titles.sort();
        titles
    };
    assert_eq!(titles(w.copy.store()), ["Kept", "Typed on a long trip"]);
    let outcome = send(&w.copy, &w.account);
    assert!(outcome.ok, "{outcome:?}");
    w.copy.answered(&outcome).unwrap();
    pump(&w.copy, &w.account);
    assert!(w.copy.pending().unwrap().is_empty());
    assert_same(&w.copy, &w.account);
}

#[test]
fn after_a_restore_pending_changes_are_kept_as_overwritten_versions() {
    let w = world();
    let task = elsewhere(
        &w.other,
        "create_task",
        json!({"title": "Before the Restore", "description": ""}),
    );
    pump(&w.copy, &w.account);
    local(
        &w.copy,
        "patch_task",
        json!({"id": task["id"], "expectedRevision": task["revision"], "title": "Typed before it"}),
    );
    local(
        &w.copy,
        "create_task",
        json!({"title": "New before it", "description": ""}),
    );
    w.account.mark_feed_restored().unwrap();
    rebuild(&w.copy, &w.account, true);
    // Not applied: the Restore was the person's choice to go back.
    let shown = w
        .copy
        .store()
        .get_task(task["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(shown.title, "Before the Restore");
    let waiting = w.copy.pending().unwrap();
    assert_eq!(waiting.len(), 2);
    assert!(waiting.iter().all(|c| c.keep_as_overwritten));
    for _ in 0..2 {
        let outcome = send(&w.copy, &w.account);
        assert!(outcome.ok, "{outcome:?}");
        w.copy.answered(&outcome).unwrap();
    }
    pump(&w.copy, &w.account);
    let kept = w.account.list_overwritten(false).unwrap();
    let mut what: Vec<(String, String)> = kept
        .iter()
        .map(|v| (v.kind.clone(), v.field.clone()))
        .collect();
    what.sort();
    assert_eq!(
        what,
        [
            ("new".into(), "new".into()),
            ("task".into(), "title".into())
        ]
    );
    let title = kept.iter().find(|v| v.field == "title").unwrap();
    assert_eq!(title.value, json!({"title": "Typed before it"}));
    assert_eq!(title.item_title.as_deref(), Some("Before the Restore"));
    assert_same(&w.copy, &w.account);
}

#[test]
fn pending_changes_survive_closing_the_app() {
    let w = world();
    let task = local(
        &w.copy,
        "create_task",
        json!({"title": "Offline idea", "description": ""}),
    );
    let path = w.copy_path.clone();
    drop(w.copy);
    let copy = DeviceCopy::open(&path, ACCOUNT).unwrap();
    assert_eq!(copy.unanswered().unwrap().len(), 1);
    assert_eq!(
        title(copy.store(), task["id"].as_str().unwrap()),
        "Offline idea"
    );
    send_and_answer(&copy, &w.account);
    pump(&copy, &w.account);
    assert_same(&copy, &w.account);
    // A copy belongs to one Account.
    assert!(matches!(
        DeviceCopy::open(&path, "acct-someone-else"),
        Err(TaskError::InvalidAccountId)
    ));
}

#[test]
fn outside_changes_name_only_what_others_did() {
    let w = world();
    let start = w.copy.outside_changes(None).unwrap();
    assert!(!start.changed);
    local(
        &w.copy,
        "create_task",
        json!({"title": "Mine", "description": ""}),
    );
    send_and_answer(&w.copy, &w.account);
    pump(&w.copy, &w.account);
    let own = w.copy.outside_changes(Some(start.latest)).unwrap();
    assert!(!own.changed, "the device's own change is not outside");
    let theirs = elsewhere(
        &w.other,
        "create_task",
        json!({"title": "Theirs", "description": ""}),
    );
    pump(&w.copy, &w.account);
    let seen = w.copy.outside_changes(Some(own.latest)).unwrap();
    assert!(seen.changed);
    assert_eq!(
        seen.created_tasks,
        vec![theirs["id"].as_str().unwrap().to_owned()]
    );
    assert!(!w.copy.outside_changes(Some(seen.latest)).unwrap().changed);
}

#[test]
fn an_image_waits_with_its_bytes_and_one_from_elsewhere_is_fetched() {
    let w = world();
    let task = local(
        &w.copy,
        "create_task",
        json!({"title": "Receipt", "description": ""}),
    );
    let task_id = task["id"].as_str().unwrap();
    let image_id = "7d6c2b1e-58a4-4c8e-9a43-3f0e0c7b5a10";
    let added = w
        .copy
        .apply_local_image(
            image_id,
            AddTaskImage {
                task_id: task_id.into(),
                media_type: "image/png".into(),
                bytes: PNG.to_vec(),
            },
        )
        .unwrap();
    assert_eq!(added.answer.unwrap()["id"], image_id);
    assert_eq!(w.copy.store().read_task_image(image_id).unwrap().1, PNG);
    send_and_answer(&w.copy, &w.account);
    send_and_answer(&w.copy, &w.account);
    pump(&w.copy, &w.account);
    // The copy keeps the bytes it had; the Account's row names them.
    assert_eq!(w.copy.store().read_task_image(image_id).unwrap().1, PNG);
    assert_eq!(w.account.task_image(image_id).unwrap().id, image_id);
    assert_same(&w.copy, &w.account);
    // An image another client added arrives described only.
    let other_id = "0b9a3e4c-2d1f-4f7a-8e65-91c2d3b4a5f6";
    w.account
        .run_stored_image(
            StoredImage::of(other_id, task_id, "image/png", PNG).unwrap(),
            w.account.feed_last_seq().unwrap(),
            "elsewhere:image".into(),
        )
        .unwrap();
    pump(&w.copy, &w.account);
    assert!(matches!(
        w.copy.store().read_task_image(other_id),
        Err(TaskError::TaskImageElsewhere)
    ));
    assert!(w.copy.keep_image_bytes(other_id, b"not the image").is_err());
    w.copy.keep_image_bytes(other_id, PNG).unwrap();
    assert_eq!(w.copy.store().read_task_image(other_id).unwrap().1, PNG);
}

#[test]
fn a_refusal_the_copy_saw_too_is_sent_and_recorded_once() {
    let w = world();
    // An empty title is refused by the copy at once, as the window shows
    // today; the Account records the attempt too.
    let change = w
        .copy
        .apply_local("create_task", json!({"title": "", "description": ""}))
        .unwrap();
    assert!(change.answer.is_err());
    match send_and_answer(&w.copy, &w.account) {
        Answered::Refused { .. } => {}
        kept => panic!("expected a refusal, got {kept:?}"),
    }
    pump(&w.copy, &w.account);
    assert_same(&w.copy, &w.account);
}

#[test]
fn a_feed_with_a_gap_is_refused_and_changes_nothing() {
    let w = world();
    elsewhere(
        &w.other,
        "create_task",
        json!({"title": "One", "description": ""}),
    );
    elsewhere(
        &w.other,
        "create_task",
        json!({"title": "Two", "description": ""}),
    );
    let FeedRead::Entries { entries, .. } = w.account.feed_after(0, 10).unwrap() else {
        panic!()
    };
    assert!(matches!(
        w.copy.apply_feed(&entries[1..]),
        Err(TaskError::InvalidFeedPosition)
    ));
    assert_eq!(w.copy.last_seq().unwrap(), 0);
    pump(&w.copy, &w.account);
    assert_same(&w.copy, &w.account);
}

/// A device's change is no longer refused for a stale revision (ADR 0021),
/// and the refusals it can still meet (a loop, a limit) write no Audit
/// Entry: the feed brings nothing for it, the change waits invisibly, and
/// the Account's answer settles it.
#[test]
fn a_refusal_the_feed_says_nothing_of_is_settled_by_its_answer() {
    let w = world();
    let (a, b) = two_lists(&w);
    local(
        &w.copy,
        "move_list",
        json!({"id": a["id"], "expectedRevision": a["revision"], "parentId": b["id"]}),
    );
    elsewhere(
        &w.other,
        "move_list",
        json!({"id": b["id"], "expectedRevision": b["revision"], "parentId": a["id"]}),
    );
    let outcome = send(&w.copy, &w.account);
    assert!(!outcome.ok);
    assert_eq!(outcome.seq, None);
    pump(&w.copy, &w.account);
    assert_eq!(w.copy.pending().unwrap().len(), 1);
    assert_eq!(
        parent(w.copy.store(), &b),
        a["id"].as_str().map(str::to_owned)
    );
    match w.copy.answered(&outcome).unwrap() {
        Answered::Refused { refusal, .. } => assert_eq!(refusal.code, "invalid_input"),
        kept => panic!("expected a refusal, got {kept:?}"),
    }
    assert!(w.copy.pending().unwrap().is_empty());
    assert_eq!(parent(w.copy.store(), &a), None);
    assert_same(&w.copy, &w.account);
}
