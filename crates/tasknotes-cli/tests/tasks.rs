//! Adapter contract: Task CRUD through the separate `tasknotes` process.

mod common;

use common::{Cli, error_code};
use serde_json::Value;
use tasknotes_core::tasks::{SortMode, TaskView};

fn create(cli: &Cli, title: &str) -> Value {
    cli.ok(&["task", "create", "--title", title])["item"].clone()
}

#[test]
fn a_task_created_by_the_cli_is_readable_with_stable_id_and_revision() {
    let cli = Cli::trusted();
    let created = cli.ok(&[
        "task",
        "create",
        "--title",
        "  Book the dentist  ",
        "--description",
        "Ask for a morning slot",
    ]);
    let item = &created["item"];
    assert_eq!(item["title"], "Book the dentist");
    assert_eq!(item["status"], "ready");
    assert_eq!(item["priority"], "medium");
    assert_eq!(item["progress"], 0);
    assert_eq!(item["revision"], 1);
    assert_eq!(item["removed"], false);
    assert!(item["list_id"].is_null());

    let id = item["id"].as_str().unwrap();
    let fetched = cli.ok(&["task", "get", id]);
    assert_eq!(fetched["item"], *item);

    let missing = cli.run(&["task", "get", "00000000-0000-4000-8000-000000000000"]);
    assert_eq!(error_code(&missing, 3), "not_found");
}

#[test]
fn listing_pages_fifty_tasks_by_default_and_follows_next_cursor() {
    if common::local_only() {
        return; // A test of the local data file.
    }
    let cli = Cli::trusted();
    {
        let store = tasknotes_core::tasks::TaskStore::open(&cli.db()).unwrap();
        for n in 0..55 {
            store
                .create_task(tasknotes_core::tasks::CreateTask {
                    title: format!("Synthetic chore {n:02}"),
                    description: String::new(),
                })
                .unwrap();
        }
    }
    let first = cli.ok(&["task", "list"]);
    assert_eq!(first["items"].as_array().unwrap().len(), 50);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = cli.ok(&["task", "list", "--cursor", cursor]);
    assert_eq!(second["items"].as_array().unwrap().len(), 5);
    assert!(second["next_cursor"].is_null());

    let mut ids: Vec<_> = first["items"]
        .as_array()
        .unwrap()
        .iter()
        .chain(second["items"].as_array().unwrap())
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(
        ids.len(),
        55,
        "no Task repeats or goes missing across pages"
    );

    let small = cli.ok(&["task", "list", "--limit", "2"]);
    assert_eq!(small["items"].as_array().unwrap().len(), 2);
}

#[test]
fn listing_filters_by_text_status_priority_tag_list_and_removed() {
    let cli = Cli::trusted();
    let list = cli.ok(&["list", "create", "--name", "Home"])["item"].clone();
    let list_id = list["id"].as_str().unwrap();
    let paint = cli.ok(&[
        "task",
        "create",
        "--title",
        "Paint the fence",
        "--list",
        list_id,
    ])["item"]
        .clone();
    let taxes = create(&cli, "File taxes");
    let taxes = cli.ok(&[
        "task",
        "change",
        taxes["id"].as_str().unwrap(),
        "--revision",
        "1",
        "--priority",
        "very_high",
        "--progress",
        "30",
    ])["item"]
        .clone();
    cli.ok(&[
        "task",
        "details",
        taxes["id"].as_str().unwrap(),
        "--revision",
        "2",
        "--tag",
        "money",
    ]);
    let old = create(&cli, "Old idea");
    cli.ok(&[
        "task",
        "remove",
        old["id"].as_str().unwrap(),
        "--revision",
        "1",
    ]);

    let titles = |args: &[&str]| -> Vec<String> {
        let mut full = vec!["task", "list"];
        full.extend_from_slice(args);
        cli.ok(&full)["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    };
    // Fixed group order: In Progress before Ready.
    assert_eq!(titles(&[]), ["File taxes", "Paint the fence"]);
    assert_eq!(titles(&["--text", "fence"]), ["Paint the fence"]);
    assert_eq!(titles(&["--status", "in_progress"]), ["File taxes"]);
    assert_eq!(titles(&["--priority", "very_high"]), ["File taxes"]);
    assert_eq!(titles(&["--tag", "MONEY"]), ["File taxes"]);
    assert_eq!(titles(&["--list", list_id]), ["Paint the fence"]);
    assert_eq!(titles(&["--inbox"]), ["File taxes"]);
    assert_eq!(titles(&["--removed"]), ["Old idea"]);
    assert_eq!(
        titles(&["--sort", "newest"]),
        ["File taxes", "Paint the fence"]
    );
    assert_eq!(paint["list_id"], list["id"]);
}

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_owned()
}

#[test]
fn a_task_is_edited_progressed_moved_removed_and_restored_through_the_cli() {
    let cli = Cli::trusted();
    let task = cli.ok(&[
        "task",
        "create",
        "--title",
        "Write the newsletter",
        "--description",
        "Three short sections",
    ])["item"]
        .clone();
    let tid = id(&task);

    // A partial update keeps the description.
    let task = cli.ok(&[
        "task",
        "update",
        &tid,
        "--revision",
        "1",
        "--title",
        "Write the June newsletter",
    ])["item"]
        .clone();
    assert_eq!(task["description"], "Three short sections");
    assert_eq!(task["revision"], 2);

    let task = cli.ok(&[
        "task",
        "progress",
        &tid,
        "--revision",
        "2",
        "--progress",
        "60",
        "--next-step",
        "Proofread section two",
        "--note",
        "Drafted sections one and two",
    ])["item"]
        .clone();
    assert_eq!(
        (
            task["status"].as_str(),
            task["progress"].as_u64(),
            task["next_step"].as_str()
        ),
        (Some("in_progress"), Some(60), Some("Proofread section two"))
    );
    let history = cli.ok(&["task", "history", &tid]);
    assert_eq!(history["items"][0]["note"], "Drafted sections one and two");
    assert_eq!(history["items"][0]["previous_progress"], 0);

    let task = cli.ok(&[
        "task",
        "details",
        &tid,
        "--revision",
        "3",
        "--tag",
        "writing",
        "--deadline",
        "2031-06-30",
    ])["item"]
        .clone();
    assert_eq!(task["tags"], serde_json::json!(["writing"]));
    assert_eq!(task["deadline"], "2031-06-30");
    // Changing only the deadline keeps the Tags.
    let task =
        cli.ok(&["task", "details", &tid, "--revision", "4", "--no-deadline"])["item"].clone();
    assert_eq!(task["tags"], serde_json::json!(["writing"]));
    assert!(task["deadline"].is_null());

    let list = cli.ok(&["list", "create", "--name", "Writing"])["item"].clone();
    let lid = id(&list);
    let task = cli.ok(&["task", "move", &tid, "--revision", "5", "--list", &lid])["item"].clone();
    assert_eq!(task["list_id"].as_str(), Some(lid.as_str()));

    let task = cli.ok(&["task", "remove", &tid, "--revision", "6"])["item"].clone();
    assert_eq!(task["removed"], true);
    assert!(
        cli.ok(&["task", "list"])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let task = cli.ok(&["task", "restore", &tid, "--revision", "7"])["item"].clone();
    assert_eq!(
        (
            task["removed"].as_bool(),
            task["progress"].as_u64(),
            task["status"].as_str()
        ),
        (Some(false), Some(60), Some("in_progress")),
        "restore keeps details and work status"
    );
    let task = cli.ok(&["task", "move", &tid, "--revision", "8", "--inbox"])["item"].clone();
    assert!(task["list_id"].is_null());
    let task = cli.ok(&[
        "task",
        "change",
        &tid,
        "--revision",
        "9",
        "--status",
        "completed",
    ])["item"]
        .clone();
    assert_eq!(task["progress"], 100);
}

#[test]
fn lists_are_created_renamed_removed_and_restored_through_the_cli() {
    if common::local_only() {
        return; // A test of the local data file.
    }
    let cli = Cli::trusted();
    let list = cli.ok(&["list", "create", "--name", "Garden"])["item"].clone();
    let lid = id(&list);
    let list = cli.ok(&[
        "list",
        "rename",
        &lid,
        "--revision",
        "1",
        "--name",
        "Vegetable garden",
    ])["item"]
        .clone();
    assert_eq!(list["name"], "Vegetable garden");
    cli.ok(&["task", "create", "--title", "Sow beans", "--list", &lid]);

    // A List holding a Task is removed only with the person's approval in
    // the desktop (owner decision B); restoring it needs none.
    let run = cli.run(&["list", "remove", &lid, "--revision", "2"]);
    assert_eq!(error_code(&run, 5), "needs_approval");
    let asked = cli.ok(&["bulk", "preview", "--action", "remove_list", "--id", &lid]);
    tasknotes_core::tasks::TaskStore::open(&cli.db())
        .unwrap()
        .approve_bulk_request(asked["item"]["request_id"].as_str().unwrap())
        .unwrap();
    assert!(
        cli.ok(&["list", "list"])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        cli.ok(&["list", "list", "--include-removed"])["items"][0]["removed"],
        true
    );
    // The Task is hidden with its List, not individually Removed.
    assert!(
        cli.ok(&["task", "list"])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    cli.ok(&["list", "restore", &lid, "--revision", "3"]);
    assert_eq!(cli.ok(&["task", "list"])["items"][0]["title"], "Sow beans");
}

#[test]
fn cli_changes_and_refusals_appear_in_the_audit_log_without_task_text() {
    let cli = Cli::trusted();
    let task = cli.ok(&[
        "task",
        "create",
        "--title",
        "Renew insurance",
        "--description",
        "policy 12345",
    ])["item"]
        .clone();
    let tid = id(&task);
    cli.ok(&[
        "task",
        "update",
        &tid,
        "--revision",
        "1",
        "--title",
        "Renew car insurance",
    ]);
    let stale = cli.run(&[
        "task",
        "update",
        &tid,
        "--revision",
        "1",
        "--title",
        "Stale",
    ]);
    assert_eq!(error_code(&stale, 4), "revision_conflict");

    let audit = cli.ok(&["audit", "list", "--entity", &tid]);
    let rows: Vec<_> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["interface"].as_str().unwrap().to_owned(),
                e["action"].as_str().unwrap().to_owned(),
                e["outcome"].as_str().unwrap().to_owned(),
                e["error_code"].as_str().map(str::to_owned),
            )
        })
        .collect();
    let row = |a: &str, o: &str, c: Option<&str>| {
        (
            "cli".to_owned(),
            a.to_owned(),
            o.to_owned(),
            c.map(str::to_owned),
        )
    };
    assert_eq!(
        rows,
        vec![
            row("task.update", "rejected", Some("revision_conflict")),
            row("task.update", "applied", None),
            row("task.create", "applied", None),
        ]
    );
    let text = audit.to_string();
    assert!(!text.contains("insurance") && !text.contains("12345") && !text.contains("Stale"));

    let paged = cli.ok(&["audit", "list", "--limit", "2"]);
    let next = paged["next_cursor"].as_str().unwrap();
    assert_eq!(
        cli.ok(&["audit", "list", "--cursor", next])["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// Ticket 09: Difficulty is read, set, cleared, filtered and sorted through
/// the CLI; the envelope carries `difficulty`, `null` for No Difficulty.
#[test]
fn difficulty_is_set_cleared_filtered_and_sorted_through_the_cli() {
    let cli = Cli::trusted();
    let plain = create(&cli, "Synthetic plain");
    assert!(plain["difficulty"].is_null());
    assert!(plain.as_object().unwrap().contains_key("difficulty"));
    let easy = create(&cli, "Synthetic easy");
    let hard = create(&cli, "Synthetic hard");

    let changed = cli.ok(&[
        "task",
        "change",
        &id(&hard),
        "--revision",
        "1",
        "--difficulty",
        "very_hard",
    ])["item"]
        .clone();
    assert_eq!(changed["difficulty"], "very_hard");
    assert_eq!(changed["revision"], 2);
    cli.ok(&[
        "task",
        "change",
        &id(&easy),
        "--revision",
        "1",
        "--difficulty",
        "easy",
    ]);

    let titles = |args: &[&str]| -> Vec<String> {
        let mut full = vec!["task", "list"];
        full.extend_from_slice(args);
        cli.ok(&full)["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        titles(&["--sort", "difficulty"]),
        ["Synthetic hard", "Synthetic easy", "Synthetic plain"]
    );
    assert_eq!(titles(&["--difficulty", "easy"]), ["Synthetic easy"]);
    assert_eq!(titles(&["--difficulty", "none"]), ["Synthetic plain"]);

    let cleared = cli.ok(&[
        "task",
        "change",
        &id(&hard),
        "--revision",
        "2",
        "--difficulty",
        "none",
    ])["item"]
        .clone();
    assert!(cleared["difficulty"].is_null());
    assert_eq!(cleared["revision"], 3);

    let wrong = cli.run(&[
        "task",
        "change",
        &id(&hard),
        "--revision",
        "3",
        "--difficulty",
        "brutal",
    ]);
    assert_eq!(error_code(&wrong, 2), "invalid_input");
    assert!(
        wrong.json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--difficulty must be one of: very_easy, easy, medium, hard, very_hard"),
        "{}",
        wrong.json
    );
    let wrong_filter = cli.run(&["task", "list", "--difficulty", "brutal"]);
    assert_eq!(error_code(&wrong_filter, 2), "invalid_input");
    assert!(
        wrong_filter.json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("very_easy, easy, medium, hard, very_hard, none"),
        "{}",
        wrong_filter.json
    );
    // The usage text names `none` for both the change and the filter.
    let usage = cli.run(&["task", "bogus"]);
    assert_eq!(error_code(&usage, 2), "invalid_input");
    let usage = usage.json["error"]["message"].as_str().unwrap().to_owned();
    assert!(
        usage.contains(
            "task change ID --revision N [--status S] [--priority P] [--difficulty D|none]"
        ),
        "{usage}"
    );
    assert!(
        usage.contains("task list [--status S] [--priority P] [--difficulty D|none]"),
        "{usage}"
    );
}

/// Ticket 10: Won't Do is set, cleared and filtered through the CLI; the
/// envelope carries `wont_do`, and the history records the transition.
#[test]
fn wont_do_is_set_cleared_and_filtered_through_the_cli() {
    let cli = Cli::trusted();
    let open = create(&cli, "Synthetic open");
    assert_eq!(open["wont_do"], false);
    let aside = create(&cli, "Synthetic set aside");
    let started = cli.ok(&[
        "task",
        "change",
        &id(&aside),
        "--revision",
        "1",
        "--progress",
        "40",
    ])["item"]
        .clone();
    assert_eq!(started["status"], "in_progress");

    let marked = cli.ok(&[
        "task",
        "change",
        &id(&aside),
        "--revision",
        "2",
        "--wont-do",
        "true",
    ])["item"]
        .clone();
    assert_eq!(marked["status"], "completed");
    assert_eq!(marked["wont_do"], true);
    assert_eq!(marked["progress"], 40);
    assert_eq!(marked["revision"], 3);

    let history = cli.ok(&["task", "history", &id(&aside)])["items"][0].clone();
    assert_eq!(history["previous_wont_do"], false);
    assert_eq!(history["wont_do"], true);
    assert_eq!(history["previous_status"], "in_progress");
    assert_eq!(history["status"], "completed");

    let titles = |args: &[&str]| -> Vec<String> {
        let mut full = vec!["task", "list"];
        full.extend_from_slice(args);
        cli.ok(&full)["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(titles(&["--wont-do", "true"]), ["Synthetic set aside"]);
    assert_eq!(titles(&["--wont-do", "false"]), ["Synthetic open"]);

    let cleared = cli.ok(&[
        "task",
        "change",
        &id(&aside),
        "--revision",
        "3",
        "--wont-do",
        "false",
    ])["item"]
        .clone();
    assert_eq!(cleared["wont_do"], false);
    assert_eq!(cleared["status"], "in_progress");
    assert_eq!(cleared["progress"], 40);

    // Won't Do with another status is the core's refusal.
    let refused = cli.run(&[
        "task",
        "change",
        &id(&aside),
        "--revision",
        "4",
        "--wont-do",
        "true",
        "--status",
        "in_progress",
    ]);
    assert_eq!(error_code(&refused, 5), "invalid_transition");
    let wrong = cli.run(&["task", "list", "--wont-do", "maybe"]);
    assert_eq!(error_code(&wrong, 2), "invalid_input");
    assert!(
        wrong.json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--wont-do must be true or false"),
        "{}",
        wrong.json
    );
    let usage = cli.run(&["task", "bogus"]);
    let usage = usage.json["error"]["message"].as_str().unwrap().to_owned();
    assert!(usage.contains("[--wont-do true|false]"), "{usage}");
}

/// Owner decision Q48: a Completed Task names the work status it was completed
/// from, and reopening returns it there through the CLI as everywhere else.
#[test]
fn reopening_returns_a_task_to_the_status_it_was_completed_from_through_the_cli() {
    let cli = Cli::trusted();
    let change = |task: &Value, flags: &[&str]| -> Value {
        let revision = task["revision"].to_string();
        let mut args = vec![
            "task",
            "change",
            task["id"].as_str().unwrap(),
            "--revision",
            &revision,
        ];
        args.extend_from_slice(flags);
        cli.ok(&args)["item"].clone()
    };

    let ready = create(&cli, "Synthetic idea");
    assert!(ready["completed_from"].is_null());
    let done = change(&ready, &["--status", "completed"]);
    assert_eq!(done["completed_from"], "ready");
    let read = cli.ok(&["task", "get", &id(&done)])["item"].clone();
    assert_eq!(read["completed_from"], "ready");
    let reopened = change(&done, &["--status", "ready"]);
    assert_eq!(
        (
            &reopened["status"],
            &reopened["progress"],
            &reopened["completed_from"]
        ),
        (&Value::from("ready"), &Value::from(0), &Value::Null)
    );

    let started = change(&create(&cli, "Synthetic draft"), &["--progress", "40"]);
    let done = change(&started, &["--status", "completed"]);
    assert_eq!(done["completed_from"], "in_progress");
    let reopened = change(&done, &["--status", "in_progress"]);
    assert_eq!(
        (&reopened["status"], &reopened["progress"]),
        (&Value::from("in_progress"), &Value::from(40))
    );
    assert!(reopened["completed_from"].is_null());
    // Set back to Ready, it keeps its 40% (2026-11-18).
    let ready = change(&reopened, &["--status", "ready"]);
    assert_eq!(
        (&ready["status"], &ready["progress"]),
        (&Value::from("ready"), &Value::from(40))
    );
}

fn titles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn custom_order_lists_one_list_and_moves_a_task_after_another_with_a_revision() {
    if common::local_only() {
        return; // A test of the local data file.
    }
    let cli = Cli::trusted();
    let list = cli.ok(&["list", "create", "--name", "Synthetic Work"])["item"].clone();
    let list_id = list["id"].as_str().unwrap();
    let make = |title: &str| {
        cli.ok(&["task", "create", "--title", title, "--list", list_id])["item"].clone()
    };
    let one = make("One");
    let two = make("Two");
    let three = make("Three");
    let custom = || cli.ok(&["task", "list", "--list", list_id, "--sort", "custom"]);
    assert_eq!(titles(&custom()), ["Three", "Two", "One"]);
    let sort_of_list = || {
        tasknotes_core::tasks::TaskStore::open(&cli.db())
            .unwrap()
            .view_sorts()
            .unwrap()
            .into_iter()
            .find(|item| item.view == TaskView::List(list_id.to_owned()))
            .map(|item| item.sort)
    };
    assert_eq!(sort_of_list(), None);

    let moved = cli.ok(&[
        "task",
        "reorder",
        three["id"].as_str().unwrap(),
        "--revision",
        "1",
        "--after",
        one["id"].as_str().unwrap(),
    ]);
    assert_eq!(moved["item"]["revision"], 2);
    assert_eq!(titles(&custom()), ["Two", "One", "Three"]);
    // The List now shows Custom in the desktop, so the person sees this order (Q37).
    assert_eq!(sort_of_list(), Some(SortMode::Custom));
    cli.ok(&[
        "task",
        "reorder",
        one["id"].as_str().unwrap(),
        "--revision",
        "1",
        "--first",
    ]);
    assert_eq!(titles(&custom()), ["One", "Two", "Three"]);

    // The revision it read is out of date now.
    let stale = cli.run(&[
        "task",
        "reorder",
        three["id"].as_str().unwrap(),
        "--revision",
        "1",
        "--first",
    ]);
    assert_eq!(error_code(&stale, 4), "revision_conflict");
    // An anchor in another work-status group is out of date too.
    cli.ok(&[
        "task",
        "change",
        two["id"].as_str().unwrap(),
        "--revision",
        "1",
        "--status",
        "in_progress",
    ]);
    let across = cli.run(&[
        "task",
        "reorder",
        one["id"].as_str().unwrap(),
        "--revision",
        "2",
        "--after",
        two["id"].as_str().unwrap(),
    ]);
    assert_eq!(error_code(&across, 4), "revision_conflict");
    let both = cli.run(&[
        "task",
        "reorder",
        one["id"].as_str().unwrap(),
        "--revision",
        "2",
        "--after",
        two["id"].as_str().unwrap(),
        "--first",
    ]);
    assert_eq!(error_code(&both, 2), "invalid_input");
    // Custom Order belongs to one List or Inbox.
    let everywhere = cli.run(&["task", "list", "--sort", "custom"]);
    assert_eq!(error_code(&everywhere, 2), "invalid_input");
    assert_eq!(
        titles(&cli.ok(&["task", "list", "--inbox", "--sort", "custom"])),
        Vec::<String>::new()
    );
    let usage = cli.run(&["task", "bogus"]);
    let usage = usage.json["error"]["message"].as_str().unwrap().to_owned();
    assert!(usage.contains("switches its List to Custom"), "{usage}");
}

#[test]
fn one_task_is_shown_in_several_lists_through_the_cli() {
    let cli = Cli::trusted();
    let personal = cli.ok(&["list", "create", "--name", "Synthetic Personal"])["item"].clone();
    let big = cli.ok(&["list", "create", "--name", "Synthetic Big Task"])["item"].clone();
    let task = create(&cli, "Synthetic trip");
    let moved = change_with(
        &cli,
        &task,
        &["move"],
        &["--list", personal["id"].as_str().unwrap()],
    );
    let shown = change_with(
        &cli,
        &moved,
        &["show-in"],
        &["--list", big["id"].as_str().unwrap()],
    );
    assert_eq!(shown["also_in"], serde_json::json!([big["id"]]));
    let in_big = cli.ok(&["task", "list", "--list", big["id"].as_str().unwrap()]);
    assert_eq!(in_big["items"][0]["id"], task["id"]);
    let hidden = change_with(
        &cli,
        &shown,
        &["hide-from"],
        &["--list", big["id"].as_str().unwrap()],
    );
    assert_eq!(hidden["also_in"], serde_json::json!([]));
    let only = cli.run(&[
        "task",
        "hide-from",
        hidden["id"].as_str().unwrap(),
        "--revision",
        &hidden["revision"].to_string(),
        "--list",
        personal["id"].as_str().unwrap(),
    ]);
    assert_eq!(error_code(&only, 2), "invalid_input");
}

fn change_with(cli: &Cli, task: &Value, verb: &[&str], extra: &[&str]) -> Value {
    let id = task["id"].as_str().unwrap().to_owned();
    let revision = task["revision"].to_string();
    let mut args = vec![
        "task",
        verb[0],
        id.as_str(),
        "--revision",
        revision.as_str(),
    ];
    args.extend_from_slice(extra);
    cli.ok(&args)["item"].clone()
}

/// Batch 5 (owner, 2026-12-09): a Tag's capitalisation can be corrected, and
/// the correction shows on every Task carrying it.
#[test]
fn a_tag_spelling_corrected_through_the_cli_shows_on_every_task() {
    let cli = Cli::trusted();
    let first = create(&cli, "Synthetic first");
    let other = create(&cli, "Synthetic other");
    for task in [&first, &other] {
        let tid = task["id"].as_str().unwrap();
        cli.ok(&[
            "task",
            "details",
            tid,
            "--revision",
            "1",
            "--tag",
            "Admin TWin",
        ]);
    }
    let fid = first["id"].as_str().unwrap();
    let saved = cli.ok(&[
        "task",
        "details",
        fid,
        "--revision",
        "2",
        "--tag",
        "Admin Twin",
    ]);
    assert_eq!(saved["item"]["tags"], serde_json::json!(["Admin Twin"]));
    let oid = other["id"].as_str().unwrap();
    let other_now = cli.ok(&["task", "get", oid]);
    assert_eq!(other_now["item"]["tags"], serde_json::json!(["Admin Twin"]));
    assert_eq!(other_now["item"]["revision"], 3);
}
