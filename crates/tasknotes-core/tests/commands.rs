//! Batch 6, Ticket 01: command envelopes and the change feed (ADR 0016).
//! A command runs one core write in one transaction, its changed rows go to
//! a gap-free feed, and a repeated `client_change_id` is answered from the
//! first result. Synthetic data only.

mod support;
use support::*;

use serde_json::{Value, json};
use tasknotes_core::audit::Interface;
use tasknotes_core::commands::{
    COMMANDS, Envelope, FEED_KEPT_MS, FeedEntry, FeedRead, FeedRow, Outcome, fed_tables,
};
use tasknotes_core::tasks::{TaskError, TaskStore};

struct World {
    _dir: TestDb,
    desktop: TaskStore,
    mcp: TaskStore,
}

fn world() -> World {
    let dir = TestDb::new();
    let path = &dir;
    World {
        desktop: open(path).unwrap(),
        mcp: open_as(path, Interface::Mcp).unwrap(),
        _dir: dir,
    }
}

fn envelope(command: &str, args: Value, read_revision: i64, id: &str) -> Envelope {
    Envelope {
        command: command.into(),
        args,
        read_revision,
        client_change_id: id.into(),
        ..Default::default()
    }
}

fn run(store: &TaskStore, command: &str, args: Value, id: &str) -> Outcome {
    let read = store.feed_last_seq().unwrap();
    store
        .run_command(envelope(command, args, read, id))
        .unwrap()
}

fn entries(store: &TaskStore, after: i64) -> Vec<FeedEntry> {
    match store.feed_after(after, 100).unwrap() {
        FeedRead::Entries { entries, .. } => entries,
        FeedRead::Resync { .. } => panic!("expected entries after {after}"),
    }
}

fn rows_of<'a>(entry: &'a FeedEntry, table: &str) -> Vec<&'a FeedRow> {
    entry.rows.iter().filter(|row| row.table == table).collect()
}

fn new_task(store: &TaskStore, title: &str, id: &str) -> Value {
    let outcome = run(
        store,
        "create_task",
        json!({"title": title, "description": ""}),
        id,
    );
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

#[test]
fn a_command_runs_one_core_write_and_feeds_the_rows_it_changed() {
    let w = world();
    let task = new_task(&w.desktop, "Synthetic plan", "c-1");
    assert_eq!(task["title"], "Synthetic plan");

    let feed = entries(&w.desktop, 0);
    assert_eq!(feed.len(), 1);
    let entry = &feed[0];
    assert_eq!(entry.seq, 1);
    assert_eq!(entry.command, "create_task");
    assert_eq!(entry.client_change_id.as_deref(), Some("c-1"));
    let tasks = rows_of(entry, "tasks");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].key, json!([task["id"]]));
    let row = tasks[0].row.as_ref().unwrap();
    assert_eq!(row["title"], "Synthetic plan");
    assert_eq!(row["revision"], task["revision"]);
    // The Audit Entry the core wrote with it travels in the same entry.
    assert_eq!(rows_of(entry, "audit_entries").len(), 1);
    // Derived search tables are rebuilt on each copy, never fed.
    assert!(entry.rows.iter().all(|row| !row.table.contains("fts")));
}

#[test]
fn a_repeated_client_change_id_is_answered_from_the_first_result() {
    let w = world();
    let task = new_task(&w.desktop, "Once", "c-1");
    let change = json!({"id": task["id"], "expectedRevision": task["revision"], "progress": 40});
    let first = run(&w.desktop, "change_task", change.clone(), "c-2");
    assert!(first.ok && !first.replayed);
    let again = run(&w.desktop, "change_task", change, "c-2");
    assert!(again.replayed);
    assert_eq!(
        (again.ok, &again.result, again.seq),
        (first.ok, &first.result, first.seq)
    );
    // Applied once: one revision, one feed entry, no refusal recorded.
    let now = w
        .desktop
        .get_task(task["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        now.revision,
        first.result.unwrap()["revision"].as_i64().unwrap()
    );
    assert_eq!(entries(&w.desktop, 0).len(), 2);
    assert_eq!(w.desktop.feed_last_seq().unwrap(), 2);
}

#[test]
fn a_refused_command_keeps_its_rejected_audit_entry_and_the_feed_stays_gap_free() {
    let w = world();
    let task = new_task(&w.mcp, "Shared", "c-1");
    let stale = json!({"id": task["id"], "expectedRevision": 99, "progress": 10});
    let refused = run(&w.mcp, "change_task", stale.clone(), "c-2");
    assert!(!refused.ok);
    assert_eq!(refused.error.as_ref().unwrap().code, "revision_conflict");
    // The refusal is recorded as it is without commands, and fed.
    let feed = entries(&w.desktop, 0);
    assert_eq!(feed.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2]);
    let audit = rows_of(&feed[1], "audit_entries");
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].row.as_ref().unwrap()["outcome"], "rejected");
    assert!(rows_of(&feed[1], "tasks").is_empty());
    // The same id again is the same refusal, not a second rejected entry.
    let again = run(&w.mcp, "change_task", stale, "c-2");
    assert!(again.replayed && !again.ok);
    assert_eq!(w.mcp.feed_last_seq().unwrap(), 2);

    let next = new_task(&w.mcp, "After", "c-3");
    assert!(next["id"].is_string());
    let seqs: Vec<i64> = entries(&w.desktop, 0).iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [1, 2, 3]);
}

#[test]
fn a_command_with_several_core_writes_is_one_feed_entry() {
    let w = world();
    let a = new_task(&w.desktop, "A", "c-1");
    let b = new_task(&w.desktop, "B", "c-2");
    // An MCP Bulk Change rehearses, then writes its request.
    let asked = run(
        &w.mcp,
        "request_bulk",
        json!({"action": {"action": "remove_tasks"}, "ids": [a["id"], b["id"]]}),
        "c-3",
    );
    assert!(asked.ok, "{asked:?}");
    let request_id = asked.result.unwrap()["request"]["id"].clone();
    let rehearsed = entries(&w.desktop, 2);
    assert_eq!(rehearsed.len(), 1);
    // Only the request was kept: the rehearsal left no Task row behind.
    assert!(rows_of(&rehearsed[0], "tasks").is_empty());
    assert_eq!(rows_of(&rehearsed[0], "bulk_requests").len(), 1);

    let approved = run(
        &w.desktop,
        "approve_bulk_request",
        json!({"id": request_id}),
        "c-4",
    );
    assert!(approved.ok, "{approved:?}");
    let applied = entries(&w.desktop, 3);
    assert_eq!(applied.len(), 1);
    assert_eq!(rows_of(&applied[0], "tasks").len(), 2);
    assert_eq!(rows_of(&applied[0], "bulk_requests").len(), 1);
}

fn details(store: &TaskStore, task: &Value, tags: &[&str], id: &str) -> Value {
    let outcome = run(
        store,
        "update_task_details",
        json!({"id": task["id"], "expectedRevision": task["revision"], "tags": tags, "dueDate": null}),
        id,
    );
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

#[test]
fn a_row_that_is_gone_is_fed_with_no_values() {
    let w = world();
    let task = new_task(&w.desktop, "Tagged", "c-1");
    let tagged = details(&w.desktop, &task, &["admin"], "c-2");
    details(&w.desktop, &tagged, &["ops"], "c-3");
    let entry = &entries(&w.desktop, 2)[0];
    let links = rows_of(entry, "task_tags");
    let gone: Vec<_> = links.iter().filter(|r| r.row.is_none()).collect();
    assert_eq!(gone.len(), 1, "{links:?}");
    assert_eq!(gone[0].key, json!([task["id"], "admin"]));
    assert!(
        links
            .iter()
            .any(|r| r.key == json!([task["id"], "ops"]) && r.row.is_some())
    );
}

#[test]
fn a_tag_respelled_is_fed_under_its_new_spelling() {
    let w = world();
    let task = new_task(&w.desktop, "Tagged", "c-1");
    let tagged = details(&w.desktop, &task, &["admin"], "c-2");
    details(&w.desktop, &tagged, &["ADMIN"], "c-3");
    let entry = &entries(&w.desktop, 2)[0];
    // A Tag's name is its key without regard to case, so both spellings
    // name the one row, which every copy now holds as "ADMIN".
    let tags = rows_of(entry, "tags");
    assert!(!tags.is_empty());
    for tag in tags {
        assert_eq!(tag.row.as_ref().unwrap()["name"], "ADMIN", "{tag:?}");
    }
    // A Task's link to it is keyed case by case: the old one is gone.
    let links = rows_of(entry, "task_tags");
    let gone: Vec<_> = links.iter().filter(|r| r.row.is_none()).collect();
    assert_eq!(gone.len(), 1, "{links:?}");
    assert_eq!(gone[0].key, json!([task["id"], "admin"]));
    assert!(
        links
            .iter()
            .any(|r| r.key == json!([task["id"], "ADMIN"]) && r.row.is_some())
    );
}

#[test]
fn the_feed_resumes_exactly_after_the_given_sequence_in_pages() {
    let w = world();
    for i in 0..5 {
        new_task(&w.desktop, &format!("T{i}"), &format!("c-{i}"));
    }
    match w.desktop.feed_after(2, 2).unwrap() {
        FeedRead::Entries { entries, last_seq } => {
            assert_eq!(entries.iter().map(|e| e.seq).collect::<Vec<_>>(), [3, 4]);
            assert_eq!(last_seq, 5);
        }
        other => panic!("{other:?}"),
    }
    assert!(entries(&w.desktop, 5).is_empty());
    assert!(matches!(
        w.desktop.feed_after(6, 10),
        Err(TaskError::InvalidFeedPosition)
    ));
    assert!(matches!(
        w.desktop.feed_after(-1, 10),
        Err(TaskError::InvalidFeedPosition)
    ));
}

#[test]
fn a_reader_older_than_thirty_days_is_told_to_resync() {
    let w = world();
    for i in 0..3 {
        new_task(&w.desktop, &format!("T{i}"), &format!("c-{i}"));
    }
    // The newest entry's time, from the store's own clock (a Durable Object
    // has no `SystemTime`).
    let now = entries(&w.desktop, 0).last().unwrap().at;
    let later = now + FEED_KEPT_MS + 1;
    w.desktop.prune_feed_at(later).unwrap();
    assert!(matches!(
        w.desktop.feed_after(0, 10).unwrap(),
        FeedRead::Resync {
            last_seq: 3,
            restored: false
        }
    ));
    assert!(matches!(
        w.desktop.feed_after(2, 10).unwrap(),
        FeedRead::Resync { .. }
    ));
    // A reader that has everything keeps reading, from the next one on.
    assert!(entries(&w.desktop, 3).is_empty());
    new_task(&w.desktop, "T3", "c-3");
    assert_eq!(entries(&w.desktop, 3)[0].seq, 4);
    // Answers older than the feed are forgotten too: the id runs again. (A
    // change's new rows take their ids from its id, so a client never sends
    // one twice for two changes; this one creates nothing.)
    let again = run(
        &w.desktop,
        "set_view_sort",
        json!({"view": {"kind": "inbox"}, "sort": "newest"}),
        "c-0",
    );
    assert!(!again.replayed);
}

#[test]
fn after_a_restore_every_reader_resyncs_and_older_commands_are_refused() {
    let w = world();
    let task = new_task(&w.desktop, "Before", "c-1");
    let restored_at = w.desktop.mark_feed_restored().unwrap();
    assert_eq!(restored_at, 2);
    for after in [0, 1] {
        assert!(matches!(
            w.desktop.feed_after(after, 10).unwrap(),
            FeedRead::Resync {
                last_seq: 2,
                restored: true
            }
        ));
    }
    assert!(entries(&w.desktop, 2).is_empty());
    // A command made from what was read before the Restore is refused, as
    // the CLI and MCP refuse today, and changes nothing.
    let stale = w.desktop.run_command(envelope(
        "change_task",
        json!({"id": task["id"], "expectedRevision": task["revision"], "progress": 10}),
        1,
        "c-2",
    ));
    assert!(matches!(stale, Err(TaskError::DatabaseRestored)));
    assert_eq!(w.desktop.feed_last_seq().unwrap(), 2);
    let fresh = run(
        &w.desktop,
        "change_task",
        json!({"id": task["id"], "expectedRevision": task["revision"], "progress": 10}),
        "c-2",
    );
    assert!(fresh.ok, "{fresh:?}");
}

#[test]
fn an_envelope_the_core_cannot_run_changes_nothing() {
    let w = world();
    for (command, args, read, id) in [
        ("no_such_command", json!({}), 0, "c-1"),
        ("create_task", json!({"title": 5}), 0, "c-1"),
        (
            "create_task",
            json!({"title": "x", "description": ""}),
            9,
            "c-1",
        ),
        (
            "create_task",
            json!({"title": "x", "description": ""}),
            0,
            "",
        ),
        (
            "create_task",
            json!({"title": "x", "description": ""}),
            0,
            &"x".repeat(101),
        ),
    ] {
        let refused = w.desktop.run_command(envelope(command, args, read, id));
        assert!(
            matches!(refused, Err(TaskError::InvalidCommand(_))),
            "{command} {read} {id}: {refused:?}"
        );
    }
    assert_eq!(w.desktop.feed_last_seq().unwrap(), 0);
    assert!(w.desktop.list_tasks(10, None).unwrap().items.is_empty());
}

#[test]
fn writes_made_outside_a_command_are_not_fed() {
    let w = world();
    w.desktop
        .create_task(tasknotes_core::tasks::CreateTask {
            title: "Direct".into(),
            description: String::new(),
        })
        .unwrap();
    assert_eq!(w.desktop.feed_last_seq().unwrap(), 0);
    new_task(&w.desktop, "Commanded", "c-1");
    let feed = entries(&w.desktop, 0);
    assert_eq!(feed.len(), 1);
    assert_eq!(rows_of(&feed[0], "tasks").len(), 1);
}

#[test]
fn the_envelope_and_its_answer_are_plain_json() {
    let parsed: Envelope = serde_json::from_value(json!({
        "command": "create_task",
        "args": {"title": "x", "description": ""},
        "read_revision": 0,
        "client_change_id": "c-1"
    }))
    .unwrap();
    let w = world();
    let outcome = w.desktop.run_command(parsed).unwrap();
    let wire = serde_json::to_value(&outcome).unwrap();
    assert_eq!(wire["ok"], true);
    assert_eq!(wire["seq"], 1);
    assert_eq!(wire["replayed"], false);
    assert_eq!(wire["result"]["title"], "x");
    let read = serde_json::to_value(w.desktop.feed_after(0, 10).unwrap()).unwrap();
    assert_eq!(read["type"], "entries");
    assert!(read["entries"][0]["rows"][0]["table"].is_string());
}

#[test]
fn every_command_name_is_one_the_core_runs() {
    let w = world();
    for name in COMMANDS {
        // Empty arguments are refused by the arguments, never as unknown.
        let refused = w.desktop.run_command(envelope(name, json!({}), 0, "c-1"));
        if let Err(TaskError::InvalidCommand(message)) = &refused {
            assert!(!message.contains("Unknown command"), "{name}: {message}");
        }
    }
    assert!(COMMANDS.contains(&"change_task"));
    assert!(!COMMANDS.contains(&"restore_backup"));
}

#[test]
fn every_table_is_either_fed_or_named_as_derived() {
    let w = world();
    let report = w.desktop.feed_coverage().unwrap();
    assert!(report.unclassified.is_empty(), "{report:?}");
    assert!(report.missing_triggers.is_empty(), "{report:?}");
    assert!(report.fed.contains(&"tasks".to_string()));
}

/// Every row of `table`, read page by page.
fn all_pages(store: &TaskStore, table: &str, limit: u32) -> (Vec<FeedRow>, usize) {
    let mut rows = Vec::new();
    let mut after = None;
    let mut pages = 0;
    loop {
        let page = store.rows_page(table, after.as_ref(), limit).unwrap();
        pages += 1;
        assert_eq!(page.table, table);
        assert!(page.rows.len() <= limit as usize);
        rows.extend(page.rows);
        match page.next_after {
            Some(next) => after = Some(next),
            None => return (rows, pages),
        }
    }
}

#[test]
fn a_new_copy_reads_every_table_in_pages_by_key() {
    let w = world();
    let mut ids = Vec::new();
    for i in 0..5 {
        let task = new_task(&w.desktop, &format!("Page {i}"), &format!("c-{i}"));
        details(&w.desktop, &task, &["alpha", "beta"], &format!("d-{i}"));
        ids.push(task["id"].as_str().unwrap().to_owned());
    }
    let (tasks, pages) = all_pages(&w.desktop, "tasks", 2);
    assert_eq!(pages, 3);
    let mut keys: Vec<String> = tasks
        .iter()
        .map(|r| r.key[0].as_str().unwrap().to_owned())
        .collect();
    let in_order = keys.clone();
    keys.sort();
    assert_eq!(keys, in_order, "pages follow the key");
    ids.sort();
    assert_eq!(keys, ids);
    // The same row shape as the feed's.
    let fed = &entries(&w.desktop, 0)[0];
    let first_fed = rows_of(fed, "tasks")[0];
    let paged = tasks.iter().find(|r| r.key == first_fed.key).unwrap();
    assert_eq!(
        paged.row.as_ref().unwrap()["title"],
        first_fed.row.as_ref().unwrap()["title"]
    );
    // A two-column key pages too: 5 Tasks with 2 Tags each.
    let (links, pages) = all_pages(&w.desktop, "task_tags", 3);
    assert_eq!((links.len(), pages), (10, 4));
    let mut seen: Vec<String> = links.iter().map(|r| r.key.to_string()).collect();
    seen.dedup();
    assert_eq!(seen.len(), 10);
    // Every page says how far the feed was when it was read.
    let page = w.desktop.rows_page("tasks", None, 100).unwrap();
    assert_eq!(page.last_seq, w.desktop.feed_last_seq().unwrap());
    assert!(page.next_after.is_none());
}

#[test]
fn every_fed_table_can_be_paged_and_others_cannot() {
    let w = world();
    new_task(&w.desktop, "Any", "c-1");
    for table in fed_tables() {
        w.desktop.rows_page(table, None, 10).unwrap();
    }
    for table in [
        "feed_state",
        "command_results",
        "notes_fts",
        "sqlite_master",
        "x\"; --",
    ] {
        assert!(
            matches!(
                w.desktop.rows_page(table, None, 10),
                Err(TaskError::InvalidCommand(_))
            ),
            "{table}"
        );
    }
    for after in [json!("not an array"), json!([1, 2]), json!([])] {
        assert!(matches!(
            w.desktop.rows_page("tasks", Some(&after), 10),
            Err(TaskError::InvalidCursor)
        ));
    }
    assert!(matches!(
        w.desktop.rows_page("tasks", None, 0),
        Err(TaskError::InvalidPageSize)
    ));
}

/// Review finding, 2026-12-11: restoring a Backup file brought back the
/// Backup's own feed, so the feed's sequence went backwards and no reader
/// was told to rebuild.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_file_restore_keeps_the_feed_moving_forward_and_every_reader_rebuilds() {
    let w = world();
    new_task(&w.desktop, "Synthetic before", "f-1");
    let backup = w.desktop.create_backup().unwrap().backup;
    new_task(&w.desktop, "Synthetic after", "f-2");
    new_task(&w.desktop, "Synthetic after too", "f-3");
    let before = w.desktop.feed_last_seq().unwrap();

    w.desktop.restore_backup(&backup.id).unwrap();

    let after = w.desktop.feed_last_seq().unwrap();
    assert!(after > before, "the sequence went from {before} to {after}");
    assert!(matches!(
        w.desktop.feed_after(before, 100).unwrap(),
        FeedRead::Resync { .. }
    ));
    // As after a Snapshot restore, a repeat of an answered change gets its
    // first answer and is not applied a second time.
    let first = new_task(&w.desktop, "Synthetic ignored", "f-3");
    assert_eq!(first["title"], "Synthetic after too");
}

/// Batch 6, Ticket 02: a remote MCP tool is not a command envelope, yet its
/// change must reach every copy. `run_fed` feeds it as one entry under the
/// tool's name and the AI interface; a call that changes nothing adds none.
#[test]
fn an_ai_call_outside_an_envelope_is_fed_as_one_entry() {
    use tasknotes_core::tasks::CreateTask;
    let w = world();
    let ((made, also), seq) = w
        .mcp
        .run_fed("task_create", |store| {
            let made = store.create_task(CreateTask {
                title: "Synthetic by an agent".into(),
                description: String::new(),
            });
            let also = store.create_task(CreateTask {
                title: "Synthetic second".into(),
                description: String::new(),
            });
            (made, also)
        })
        .unwrap();
    let (made, also) = (made.unwrap(), also.unwrap());
    assert_eq!(seq, Some(1));
    let fed = entries(&w.desktop, 0);
    assert_eq!(fed.len(), 1);
    assert_eq!(
        (
            fed[0].command.as_str(),
            fed[0].interface.as_str(),
            fed[0].client_change_id.as_deref()
        ),
        ("task_create", "mcp", None)
    );
    let tasks: Vec<&str> = rows_of(&fed[0], "tasks")
        .iter()
        .map(|row| row.row.as_ref().unwrap()["id"].as_str().unwrap())
        .collect();
    assert!(tasks.contains(&made.id.as_str()) && tasks.contains(&also.id.as_str()));

    // A read changes nothing and feeds nothing.
    let (listed, seq) = w
        .mcp
        .run_fed("task_get", |store| store.get_task(&made.id))
        .unwrap();
    assert!(listed.unwrap().is_some());
    assert_eq!(seq, None);
    // A refusal worth keeping (a stale revision) feeds its audit entry, as a
    // refused command does; the feed stays gap-free.
    let (refused, seq) = w
        .mcp
        .run_fed("task_change", |store| {
            store.change_task(tasknotes_core::tasks::ChangeTask {
                id: made.id.clone(),
                expected_revision: 99,
                status: Some(tasknotes_core::tasks::WorkStatus::InProgress),
                ..Default::default()
            })
        })
        .unwrap();
    assert!(refused.is_err());
    assert_eq!(seq, Some(2));
    assert_eq!(entries(&w.desktop, 0).len(), 2);
}

/// A write that updates a row it would otherwise insert (a sort chosen
/// again, a Note linked again, a Task shown in a List again) runs inside a
/// command and is fed: the second time used to break the feed's capture.
#[test]
fn a_row_written_again_inside_a_command_is_fed_once() {
    let w = world();
    let sort = |sort: &str, id: &str| {
        run(
            &w.desktop,
            "set_view_sort",
            json!({"view": {"kind": "inbox"}, "sort": sort}),
            id,
        )
    };
    assert!(sort("priority", "again-1").ok);
    let again = sort("difficulty", "again-2");
    assert!(again.ok, "{again:?}");
    let fed = entries(&w.desktop, again.seq.unwrap() - 1);
    assert_eq!(rows_of(&fed[0], "view_sorts").len(), 1);

    let task = new_task(&w.desktop, "Synthetic errand", "again-3");
    let note = run(
        &w.desktop,
        "create_note",
        json!({"markdown": "Synthetic"}),
        "again-4",
    )
    .result
    .unwrap();
    let link = |id: &str| {
        run(
            &w.desktop,
            "link_note",
            json!({"taskId": task["id"], "noteId": note["id"]}),
            id,
        )
    };
    let linked = link("again-5").result.unwrap();
    assert!(
        run(
            &w.desktop,
            "unlink_note",
            json!({"linkId": linked["id"]}),
            "again-6"
        )
        .ok
    );
    let relinked = link("again-7");
    assert!(relinked.ok, "{relinked:?}");
    assert_eq!(relinked.result.unwrap()["id"], linked["id"]);

    let list = run(
        &w.desktop,
        "create_list",
        json!({"name": "Synthetic"}),
        "again-8",
    )
    .result
    .unwrap();
    let show = |revision: &Value, command: &str, id: &str| {
        run(
            &w.desktop,
            command,
            json!({"id": task["id"], "expectedRevision": revision, "listId": list["id"]}),
            id,
        )
    };
    let shown = show(&task["revision"], "show_task_in", "again-9");
    assert!(shown.ok, "{shown:?}");
    let hidden = show(
        &shown.result.unwrap()["revision"],
        "hide_task_from",
        "again-10",
    );
    assert!(hidden.ok, "{hidden:?}");
    let again = show(
        &hidden.result.unwrap()["revision"],
        "show_task_in",
        "again-11",
    );
    assert!(again.ok, "{again:?}");
}
