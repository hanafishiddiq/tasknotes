//! Batch 6, Ticket 07 (ADR 0021): edits made while Offline. The same field
//! edited in two places that did not see each other is decided by the
//! clock, the edit made last winning, and the other value is kept as an
//! Overwritten Version the person can bring back. Every test runs on a file
//! and inside a Durable Object. Synthetic data only.

mod support;
use support::*;

use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};
use tasknotes_core::commands::{Envelope, Outcome};
use tasknotes_core::overwritten::{FieldEdit, Notice, OverwrittenVersion};
use tasknotes_core::tasks::TaskStore;

/// The Account's clock in these tests: edits are made at times well apart.
const NOW: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;

struct World {
    _db: TestDb,
    /// The person's Mac and their phone (the website), two devices.
    mac: TaskStore,
    phone: TaskStore,
    /// Claude, through an Agent Key.
    mcp: TaskStore,
}

fn world() -> World {
    let db = TestDb::new();
    World {
        mac: open(&db).unwrap(),
        phone: open_as(&db, Interface::Web).unwrap(),
        mcp: open_as(&db, Interface::Mcp)
            .unwrap()
            .acting_key("Synthetic agent")
            .unwrap(),
        _db: db,
    }
}

static CHANGES: AtomicU32 = AtomicU32::new(0);

/// A change one device made at `edited_at`, having read the feed up to
/// `read`, changing `fields` against what it read.
fn device(
    store: &TaskStore,
    device: &str,
    command: &str,
    args: Value,
    read: i64,
    edited_at: i64,
    fields: Vec<FieldEdit>,
) -> Outcome {
    let n = CHANGES.fetch_add(1, Ordering::SeqCst);
    store
        .run_command_at(
            Envelope {
                command: command.into(),
                args,
                read_revision: read,
                client_change_id: format!("{device}:change-{n}"),
                edited_at: Some(edited_at),
                fields,
                device_name: Some(format!("Synthetic {device}")),
                keep_as_overwritten: false,
            },
            NOW,
        )
        .unwrap()
}

/// The same, sent by a device online: it read everything there is.
fn online(
    store: &TaskStore,
    who: &str,
    command: &str,
    args: Value,
    at: i64,
    fields: Vec<FieldEdit>,
) -> Value {
    let read = store.feed_last_seq().unwrap();
    let outcome = device(store, who, command, args, read, at, fields);
    assert!(outcome.ok, "{outcome:?}");
    outcome.result.unwrap()
}

fn field(table: &str, id: &Value, name: &str, value: Value) -> FieldEdit {
    FieldEdit {
        table: table.into(),
        key: json!([id]),
        field: name.into(),
        value,
    }
}

fn new_task(w: &World, title: &str) -> Value {
    online(
        &w.mac,
        "mac",
        "create_task",
        json!({"title": title, "description": "Synthetic"}),
        NOW,
        vec![],
    )
}

fn task(store: &TaskStore, id: &Value) -> tasknotes_core::tasks::Task {
    store.get_task(id.as_str().unwrap()).unwrap().unwrap()
}

fn versions(w: &World) -> Vec<OverwrittenVersion> {
    w.mac.list_overwritten(false).unwrap()
}

#[test]
fn edits_of_different_fields_of_one_task_both_apply() {
    let w = world();
    let made = new_task(&w, "Plan the trip");
    let read = w.mac.feed_last_seq().unwrap();
    // The phone changes the priority while the Mac, offline, renames it.
    online(
        &w.phone,
        "phone",
        "change_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "priority": "high"}),
        NOW + MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "priority",
            json!({"priority": "high"}),
        )],
    );
    // The Mac's window sends the whole title and description, as it does.
    let outcome = device(
        &w.mac,
        "mac",
        "update_task",
        json!({"id": made["id"], "expectedRevision": made["revision"],
               "title": "Plan the train trip", "description": "Synthetic"}),
        read,
        NOW + 2 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Plan the train trip"}),
        )],
    );
    assert!(outcome.ok, "{outcome:?}");
    let now = task(&w.mac, &made["id"]);
    assert_eq!(now.title, "Plan the train trip");
    assert_eq!(now.priority, tasknotes_core::tasks::Priority::High);
    assert!(versions(&w).is_empty());
}

#[test]
fn a_field_unchanged_by_the_device_is_not_set_back_to_what_it_read() {
    let w = world();
    let made = new_task(&w, "Write the report");
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "description": "From the phone"}),
        NOW + 3 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "description",
            json!({"description": "From the phone"}),
        )],
    );
    // Later by the clock, but the Mac only changed the title.
    let outcome = device(
        &w.mac,
        "mac",
        "update_task",
        json!({"id": made["id"], "expectedRevision": made["revision"],
               "title": "Write the short report", "description": "Synthetic"}),
        read,
        NOW + 5 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Write the short report"}),
        )],
    );
    assert!(outcome.ok);
    let now = task(&w.mac, &made["id"]);
    assert_eq!(now.title, "Write the short report");
    assert_eq!(now.description, "From the phone");
    assert!(versions(&w).is_empty());
}

#[test]
fn the_same_field_goes_to_the_edit_made_last_by_the_clock_and_keeps_the_other() {
    let w = world();
    let made = new_task(&w, "Call the bank");
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Call the bank today"}),
        NOW + 2 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Call the bank today"}),
        )],
    );
    // Made later on the Mac, arriving later: it wins, the phone's is kept.
    let outcome = device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Call the bank on Monday"}),
        read,
        NOW + 4 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Call the bank on Monday"}),
        )],
    );
    assert!(outcome.ok);
    assert!(outcome.notices.is_empty());
    assert_eq!(task(&w.mac, &made["id"]).title, "Call the bank on Monday");
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].kind, "task");
    assert_eq!(kept[0].field, "title");
    assert_eq!(kept[0].value, json!({"title": "Call the bank today"}));
    assert_eq!(kept[0].edited_at, NOW + 2 * MINUTE);
    assert_eq!(kept[0].writer_name, "Synthetic phone");
    assert_eq!(
        kept[0].item_title.as_deref(),
        Some("Call the bank on Monday")
    );
    assert_eq!(kept[0].overwritten_at, NOW);
}

#[test]
fn an_edit_made_earlier_but_arriving_later_loses_and_is_kept() {
    let w = world();
    let made = new_task(&w, "Book the dentist");
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Book the dentist for May"}),
        NOW + 10 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Book the dentist for May"}),
        )],
    );
    let outcome = device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Book the dentist (plane)"}),
        read,
        NOW + 4 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Book the dentist (plane)"}),
        )],
    );
    // Not a refusal: the change is taken, its value kept aside.
    assert!(outcome.ok, "{outcome:?}");
    assert_eq!(
        outcome.notices,
        [Notice::Overwritten {
            kind: "task".into(),
            id: made["id"].as_str().unwrap().into(),
            field: "title".into(),
        }]
    );
    assert_eq!(task(&w.mac, &made["id"]).title, "Book the dentist for May");
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].value, json!({"title": "Book the dentist (plane)"}));
    assert_eq!(kept[0].edited_at, NOW + 4 * MINUTE);
    assert_eq!(kept[0].writer_name, "Synthetic mac");
    assert!(kept[0].writer.starts_with("device:mac"));
}

#[test]
fn on_a_tie_the_edit_that_reached_the_account_first_wins() {
    let w = world();
    let made = new_task(&w, "Water the plants");
    let read = w.mac.feed_last_seq().unwrap();
    let at = NOW + 7 * MINUTE;
    online(
        &w.phone,
        "phone",
        "change_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "priority": "low"}),
        at,
        vec![field(
            "tasks",
            &made["id"],
            "priority",
            json!({"priority": "low"}),
        )],
    );
    device(
        &w.mac,
        "mac",
        "change_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "priority": "very_high"}),
        read,
        at,
        vec![field(
            "tasks",
            &made["id"],
            "priority",
            json!({"priority": "very_high"}),
        )],
    );
    assert_eq!(
        task(&w.mac, &made["id"]).priority,
        tasknotes_core::tasks::Priority::Low
    );
    assert_eq!(versions(&w)[0].value, json!({"priority": "very_high"}));
}

#[test]
fn a_note_body_is_kept_whole_never_merged() {
    let w = world();
    let note = online(
        &w.mac,
        "mac",
        "create_note",
        json!({"markdown": "# Packing\n\n- socks"}),
        NOW,
        vec![],
    );
    let read = w.mac.feed_last_seq().unwrap();
    let phone_text = "# Packing\n\n- socks\n- charger";
    online(
        &w.phone,
        "phone",
        "update_note",
        json!({"id": note["id"], "expectedRevision": note["revision"], "markdown": phone_text}),
        NOW + MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "markdown",
            json!({"markdown": phone_text, "title": "Packing"}),
        )],
    );
    let mac_text = "# Packing list\n\n- socks\n- passport";
    device(
        &w.mac,
        "mac",
        "update_note",
        json!({"id": note["id"], "expectedRevision": note["revision"], "markdown": mac_text}),
        read,
        NOW + 2 * MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "markdown",
            json!({"markdown": mac_text, "title": "Packing list"}),
        )],
    );
    let shown = w
        .mac
        .get_note(note["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(shown.markdown, mac_text);
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].kind, "note");
    assert_eq!(kept[0].value["markdown"], phone_text);
}

#[test]
fn tags_merge_one_by_one_and_keep_no_version() {
    let w = world();
    let made = new_task(&w, "Sort the receipts");
    let tagged = online(
        &w.mac,
        "mac",
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": made["revision"], "tags": ["home", "paper"], "dueDate": null}),
        NOW,
        vec![],
    );
    let read = w.mac.feed_last_seq().unwrap();
    // The phone adds "tax" and takes "paper" off, early.
    online(
        &w.phone,
        "phone",
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": tagged["revision"], "tags": ["home", "tax"], "dueDate": null}),
        NOW + MINUTE,
        vec![
            field("tasks", &made["id"], "tag:tax", json!(true)),
            field("tasks", &made["id"], "tag:paper", json!(false)),
        ],
    );
    // The Mac, offline, adds "urgent" and, later, keeps "paper" by adding it
    // back is not something it did: it only added "urgent" and took "home"
    // off, later by the clock.
    device(
        &w.mac,
        "mac",
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": tagged["revision"], "tags": ["paper", "urgent"], "dueDate": null}),
        read,
        NOW + 2 * MINUTE,
        vec![
            field("tasks", &made["id"], "tag:urgent", json!(true)),
            field("tasks", &made["id"], "tag:home", json!(false)),
        ],
    );
    let mut tags = task(&w.mac, &made["id"]).tags;
    tags.sort();
    assert_eq!(tags, ["tax", "urgent"]);
    assert!(versions(&w).is_empty());
}

#[test]
fn a_tag_added_in_one_place_and_taken_off_in_the_other_goes_by_the_clock() {
    let w = world();
    let made = new_task(&w, "Renew the passport");
    let read = w.mac.feed_last_seq().unwrap();
    // Added on the phone later by the clock than the Mac's offline removal
    // of a tag it never had: the Mac's earlier "off" loses.
    let tagged = online(
        &w.phone,
        "phone",
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": made["revision"], "tags": ["travel"], "dueDate": null}),
        NOW + 5 * MINUTE,
        vec![field("tasks", &made["id"], "tag:travel", json!(true))],
    );
    let read_after = w.mac.feed_last_seq().unwrap();
    // A second device, which had seen "travel", took it off earlier.
    device(
        &w.mac,
        "laptop",
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": tagged["revision"], "tags": [], "dueDate": null}),
        read,
        NOW + 3 * MINUTE,
        vec![field("tasks", &made["id"], "tag:travel", json!(false))],
    );
    assert_eq!(task(&w.mac, &made["id"]).tags, ["travel"]);
    // And taken off later by the clock, it goes.
    device(
        &w.mac,
        "laptop",
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": tagged["revision"], "tags": [], "dueDate": null}),
        read,
        NOW + 9 * MINUTE,
        vec![field("tasks", &made["id"], "tag:travel", json!(false))],
    );
    assert!(task(&w.mac, &made["id"]).tags.is_empty());
    let _ = read_after;
    assert!(versions(&w).is_empty());
}

#[test]
fn order_follows_the_clock_but_keeps_no_version_and_a_move_keeps_one() {
    let w = world();
    let errands = online(
        &w.mac,
        "mac",
        "create_list",
        json!({"name": "Errands"}),
        NOW,
        vec![],
    );
    let home = online(
        &w.mac,
        "mac",
        "create_list",
        json!({"name": "Home"}),
        NOW,
        vec![],
    );
    let read = w.mac.feed_last_seq().unwrap();
    // The phone moves Home first; the Mac, later by the clock, puts Errands
    // first. Order makes no Overwritten Version.
    online(
        &w.phone,
        "phone",
        "reorder_list",
        json!({"id": home["id"], "expectedRevision": home["revision"]}),
        NOW + MINUTE,
        vec![field(
            "lists",
            &home["id"],
            "position",
            json!({"position": 0}),
        )],
    );
    let outcome = device(
        &w.mac,
        "mac",
        "reorder_list",
        json!({"id": errands["id"], "expectedRevision": errands["revision"]}),
        read,
        NOW + 2 * MINUTE,
        vec![field(
            "lists",
            &errands["id"],
            "position",
            json!({"position": 0}),
        )],
    );
    assert!(outcome.ok, "{outcome:?}");
    assert!(versions(&w).is_empty());
    // A Task moved to a List on the phone and to Inbox on the Mac, earlier:
    // the phone's List wins and the Mac's Inbox is kept.
    let made = online(
        &w.mac,
        "mac",
        "create_task",
        json!({"title": "Buy stamps", "description": "", "listId": home["id"]}),
        NOW,
        vec![],
    );
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "move_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "listId": errands["id"]}),
        NOW + 6 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "listId",
            json!({"list_id": errands["id"]}),
        )],
    );
    device(
        &w.mac,
        "mac",
        "move_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "listId": null}),
        read,
        NOW + 5 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "listId",
            json!({"list_id": null}),
        )],
    );
    assert_eq!(
        task(&w.mac, &made["id"]).list_id.as_deref(),
        errands["id"].as_str()
    );
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].field, "listId");
    assert_eq!(kept[0].value, json!({"list_id": null}));
}

#[test]
fn private_always_wins_and_an_attempt_to_open_is_kept() {
    let w = world();
    let note = online(
        &w.mac,
        "mac",
        "create_note",
        json!({"markdown": "Diary"}),
        NOW,
        vec![],
    );
    let read = w.mac.feed_last_seq().unwrap();
    // Made private on the phone, early.
    online(
        &w.phone,
        "phone",
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "excludeFromAi": true}),
        NOW + MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "private",
            json!({"exclude_from_ai": 1}),
        )],
    );
    // The Mac had opened it to AI (from a time it was private before) later
    // by the clock, without seeing the phone's choice: private still wins.
    let outcome = device(
        &w.mac,
        "mac",
        "set_note_pinned",
        json!({"id": note["id"], "pinned": true}),
        read,
        NOW + 5 * MINUTE,
        vec![field("notes", &note["id"], "pinned", json!({"pinned": 1}))],
    );
    assert!(outcome.ok);
    let opened = device(
        &w.mac,
        "mac",
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "excludeFromAi": false}),
        read,
        NOW + 6 * MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "private",
            json!({"exclude_from_ai": 0}),
        )],
    );
    assert!(opened.ok, "{opened:?}");
    let shown = w
        .mac
        .get_note(note["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert!(shown.exclude_from_ai);
    assert!(shown.pinned);
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].field, "private");
    assert_eq!(kept[0].value, json!({"exclude_from_ai": 0}));
    // Opened again after seeing it private, it opens.
    let read = w.mac.feed_last_seq().unwrap();
    device(
        &w.mac,
        "mac",
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "excludeFromAi": false}),
        read,
        NOW + 7 * MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "private",
            json!({"exclude_from_ai": 0}),
        )],
    );
    assert!(
        !w.mac
            .get_note(note["id"].as_str().unwrap())
            .unwrap()
            .unwrap()
            .exclude_from_ai
    );
}

#[test]
fn a_note_made_private_offline_stays_private_even_when_opened_later_elsewhere() {
    let w = world();
    let note = online(
        &w.mac,
        "mac",
        "create_note",
        json!({"markdown": "Health"}),
        NOW,
        vec![],
    );
    let private = online(
        &w.mac,
        "mac",
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "excludeFromAi": true}),
        NOW,
        vec![],
    );
    let _ = private;
    let read = w.mac.feed_last_seq().unwrap();
    // The phone opens it to AI; the Mac, earlier by the clock and offline,
    // made it private again after opening it once itself.
    online(
        &w.phone,
        "phone",
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "excludeFromAi": false}),
        NOW + 9 * MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "private",
            json!({"exclude_from_ai": 0}),
        )],
    );
    let opened_on_mac = device(
        &w.mac,
        "mac",
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "excludeFromAi": false}),
        read,
        NOW + 2 * MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "private",
            json!({"exclude_from_ai": 0}),
        )],
    );
    assert!(opened_on_mac.ok);
    let read_now = w.mac.feed_last_seq().unwrap();
    let _ = read_now;
    device(
        &w.mac,
        "mac",
        "set_note_exclude_from_ai",
        json!({"id": note["id"], "excludeFromAi": true}),
        read,
        NOW + 3 * MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "private",
            json!({"exclude_from_ai": 1}),
        )],
    );
    assert!(
        w.mac
            .get_note(note["id"].as_str().unwrap())
            .unwrap()
            .unwrap()
            .exclude_from_ai
    );
    // The phone's clock-later opening is kept, to open it on purpose.
    let kept = versions(&w);
    assert!(
        kept.iter()
            .any(|v| v.field == "private" && v.value == json!({"exclude_from_ai": 0}))
    );
    // And AI cannot read it.
    assert!(
        w.mcp
            .get_note(note["id"].as_str().unwrap())
            .unwrap()
            .is_none()
    );
}

#[test]
fn claude_and_the_cli_are_still_refused_when_they_read_stale_data() {
    let w = world();
    let made = new_task(&w, "Draft the invite");
    online(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Draft the party invite"}),
        NOW + MINUTE,
        vec![],
    );
    // MCP sends no edit time: its stale revision is refused, as today.
    let outcome = w
        .mcp
        .run_command_at(
            Envelope {
                command: "patch_task".into(),
                args: json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Draft"}),
                read_revision: w.mcp.feed_last_seq().unwrap(),
                client_change_id: "agent-1".into(),
                // Even if one were sent, an AI interface is not a device.
                edited_at: Some(NOW + 99 * MINUTE),
                ..Envelope::default()
            },
            NOW,
        )
        .unwrap();
    assert!(!outcome.ok);
    assert_eq!(outcome.error.unwrap().code, "revision_conflict");
    assert_eq!(task(&w.mac, &made["id"]).title, "Draft the party invite");
}

#[test]
fn claude_and_the_cli_cannot_ask_to_keep_a_change_read_before_a_restore() {
    let w = world();
    let made = new_task(&w, "Pack the tent");
    let read = w.mcp.feed_last_seq().unwrap();
    w.mac.mark_feed_restored().unwrap();
    // Only a device's change read before a Restore is kept; an AI interface
    // is told the database was restored, whatever its envelope says.
    let refused = w.mcp.run_command_at(
        Envelope {
            command: "patch_task".into(),
            args: json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Pack nothing"}),
            read_revision: read,
            client_change_id: "agent-restored".into(),
            edited_at: Some(NOW + MINUTE),
            keep_as_overwritten: true,
            ..Envelope::default()
        },
        NOW,
    );
    assert_eq!(refused.unwrap_err().code(), "database_restored");
    assert_eq!(task(&w.mac, &made["id"]).title, "Pack the tent");
    assert!(versions(&w).is_empty());
}

#[test]
fn an_accepted_ai_edit_meets_a_later_arriving_offline_edit_by_the_clock() {
    let w = world();
    let made = new_task(&w, "Order printer ink");
    let read = w.mac.feed_last_seq().unwrap();
    // Claude edits at the Account's time NOW + 3 minutes (its own clock).
    let fresh = task(&w.mcp, &made["id"]);
    let outcome = w
        .mcp
        .run_command_at(
            Envelope {
                command: "patch_task".into(),
                args: json!({"id": made["id"], "expectedRevision": fresh.revision, "title": "Order black ink"}),
                read_revision: w.mcp.feed_last_seq().unwrap(),
                client_change_id: "agent-2".into(),
                ..Envelope::default()
            },
            NOW + 3 * MINUTE,
        )
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    // The Mac's offline rename made after it wins; Claude's is kept, named.
    device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Order colour ink"}),
        read,
        NOW + 4 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Order colour ink"}),
        )],
    );
    assert_eq!(task(&w.mac, &made["id"]).title, "Order colour ink");
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].value, json!({"title": "Order black ink"}));
    assert_eq!(kept[0].writer, "agent_key:Synthetic agent");
    assert_eq!(kept[0].writer_name, "Synthetic agent");
    assert_eq!(kept[0].edited_at, NOW + 3 * MINUTE);
}

#[test]
fn a_devices_own_earlier_edits_never_meet_its_later_ones() {
    let w = world();
    let made = new_task(&w, "Fix the bike");
    let read = w.mac.feed_last_seq().unwrap();
    let first = device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Fix the bike chain"}),
        read,
        NOW + MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Fix the bike chain"}),
        )],
    );
    assert!(first.ok);
    // Made offline right after, before the first was confirmed.
    device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"] .as_i64().unwrap() + 1, "title": "Fix the bike chain and brakes"}),
        read,
        NOW + 2 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Fix the bike chain and brakes"}),
        )],
    );
    assert_eq!(
        task(&w.mac, &made["id"]).title,
        "Fix the bike chain and brakes"
    );
    assert!(versions(&w).is_empty());
}

#[test]
fn an_edit_to_an_item_removed_elsewhere_applies_inside_it_and_says_where() {
    let w = world();
    let made = new_task(&w, "Return the library books");
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "set_task_removed",
        json!({"id": made["id"], "expectedRevision": made["revision"], "removed": true}),
        NOW + MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "removed",
            json!({"removed_at": NOW}),
        )],
    );
    let outcome = device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Return the books by Friday"}),
        read,
        NOW + 2 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Return the books by Friday"}),
        )],
    );
    assert!(outcome.ok, "{outcome:?}");
    assert_eq!(
        outcome.notices,
        [Notice::KeptInRemoved {
            kind: "task".into(),
            id: made["id"].as_str().unwrap().into()
        }]
    );
    let now = task(&w.mac, &made["id"]);
    assert!(now.removed);
    assert_eq!(now.title, "Return the books by Friday");
    // Removed before the device read it: refused, as today.
    let read = w.mac.feed_last_seq().unwrap();
    let refused = device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": now.revision, "title": "Again"}),
        read,
        NOW + 3 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Again"}),
        )],
    );
    assert!(!refused.ok);
    assert_eq!(refused.error.unwrap().code, "removed");
}

#[test]
fn a_task_added_offline_to_a_list_removed_elsewhere_goes_into_that_list() {
    let w = world();
    let trip = online(
        &w.mac,
        "mac",
        "create_list",
        json!({"name": "Trip"}),
        NOW,
        vec![],
    );
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "set_list_removed",
        json!({"id": trip["id"], "expectedRevision": trip["revision"], "removed": true}),
        NOW + MINUTE,
        vec![field(
            "lists",
            &trip["id"],
            "removed",
            json!({"removed_at": NOW}),
        )],
    );
    let outcome = device(
        &w.mac,
        "mac",
        "create_task",
        json!({"title": "Pack sunscreen", "description": "", "listId": trip["id"]}),
        read,
        NOW + 2 * MINUTE,
        vec![],
    );
    assert!(outcome.ok, "{outcome:?}");
    let made = outcome.result.unwrap();
    assert_eq!(
        task(&w.mac, &made["id"]).list_id.as_deref(),
        trip["id"].as_str()
    );
    assert!(
        w.mac
            .list_removed("", 100, None)
            .unwrap()
            .items
            .iter()
            .any(|i| i.id == trip["id"])
    );
    assert_eq!(
        outcome.notices,
        [Notice::KeptInRemoved {
            kind: "list".into(),
            id: trip["id"].as_str().unwrap().into()
        }]
    );
}

#[test]
fn a_list_made_offline_with_a_name_taken_meanwhile_is_numbered() {
    let w = world();
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "create_list",
        json!({"name": "Work"}),
        NOW + MINUTE,
        vec![],
    );
    let outcome = device(
        &w.mac,
        "mac",
        "create_list",
        json!({"name": "work"}),
        read,
        NOW + 2 * MINUTE,
        vec![],
    );
    assert!(outcome.ok, "{outcome:?}");
    let made = outcome.result.unwrap();
    assert_eq!(made["name"], "work 2");
    assert_eq!(
        outcome.notices,
        [Notice::Renamed {
            kind: "list".into(),
            id: made["id"].as_str().unwrap().into(),
            name: "work 2".into(),
        }]
    );
    // Online the window says so instead, as today.
    let read = w.mac.feed_last_seq().unwrap();
    let folder = device(
        &w.mac,
        "mac",
        "create_note_folder",
        json!({"name": "Ideas"}),
        read,
        NOW,
        vec![],
    );
    assert!(folder.ok);
    online(
        &w.phone,
        "phone",
        "create_note_folder",
        json!({"name": "Recipes"}),
        NOW,
        vec![],
    );
    let renamed = device(
        &w.mac,
        "mac",
        "rename_note_folder",
        json!({"id": folder.result.as_ref().unwrap()["id"], "expectedRevision": 1, "name": "Recipes"}),
        read + 1,
        NOW + MINUTE,
        vec![field(
            "note_folders",
            &folder.result.as_ref().unwrap()["id"],
            "name",
            json!({"name": "Recipes", "name_fold": "recipes"}),
        )],
    );
    assert!(renamed.ok, "{renamed:?}");
    assert_eq!(renamed.result.unwrap()["name"], "Recipes 2");
}

#[test]
fn a_kept_version_can_be_brought_back_dismissed_and_shown_again() {
    let w = world();
    let made = new_task(&w, "Plan the garden");
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Plan the vegetable garden"}),
        NOW + 9 * MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Plan the vegetable garden"}),
        )],
    );
    device(
        &w.mac,
        "mac",
        "patch_task",
        json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Plan the herb garden"}),
        read,
        NOW + MINUTE,
        vec![field(
            "tasks",
            &made["id"],
            "title",
            json!({"title": "Plan the herb garden"}),
        )],
    );
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(w.mac.count_overwritten().unwrap(), 1);
    // Bring it back: a new edit now; the value it replaces is kept in turn.
    let back = online(
        &w.mac,
        "mac",
        "bring_back_overwritten",
        json!({"id": kept[0].id}),
        NOW + 20 * MINUTE,
        vec![],
    );
    assert_eq!(back["broughtBack"], true);
    let now = task(&w.mac, &made["id"]);
    assert_eq!(now.title, "Plan the herb garden");
    assert!(now.revision > made["revision"].as_i64().unwrap() + 1);
    // Like any edit, it is in the Task's history, at the revision it made.
    let history = w
        .mac
        .list_audit_entries(made["id"].as_str(), 20, None)
        .unwrap()
        .items;
    let newest = history.first().unwrap();
    assert_eq!(newest.action.as_str(), "task.update");
    assert_eq!(newest.revision, Some(now.revision));
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].value, json!({"title": "Plan the vegetable garden"}));
    // Dismiss hides it, nothing is deleted, and it can be shown again.
    online(
        &w.mac,
        "mac",
        "dismiss_overwritten",
        json!({"id": kept[0].id}),
        NOW,
        vec![],
    );
    assert!(versions(&w).is_empty());
    assert_eq!(w.mac.count_overwritten().unwrap(), 0);
    let all = w.mac.list_overwritten(true).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|v| v.dismissed_at.is_some()));
    online(
        &w.mac,
        "mac",
        "undismiss_overwritten",
        json!({"id": kept[0].id}),
        NOW,
        vec![],
    );
    assert_eq!(versions(&w).len(), 1);
    // And the one brought back stays brought back.
    let again = w
        .mac
        .run_command(Envelope {
            command: "dismiss_overwritten".into(),
            args: json!({"id": "no-such-version"}),
            read_revision: w.mac.feed_last_seq().unwrap(),
            client_change_id: "mac:missing".into(),
            ..Envelope::default()
        })
        .unwrap();
    assert_eq!(again.error.unwrap().code, "not_found");
}

#[test]
fn changes_read_before_a_restore_are_kept_as_overwritten_versions_instead() {
    let w = world();
    let made = new_task(&w, "Tidy the shed");
    let read = w.mac.feed_last_seq().unwrap();
    w.mac.mark_feed_restored().unwrap();
    let base = |command: &str, args: Value, fields: Vec<FieldEdit>, n: u32| Envelope {
        command: command.into(),
        args,
        read_revision: read,
        client_change_id: format!("mac:before-restore-{n}"),
        edited_at: Some(NOW + MINUTE),
        fields,
        device_name: Some("Synthetic mac".into()),
        keep_as_overwritten: true,
    };
    let edit = w
        .mac
        .run_command_at(
            base(
                "patch_task",
                json!({"id": made["id"], "expectedRevision": made["revision"], "title": "Tidy the garden shed"}),
                vec![field("tasks", &made["id"], "title", json!({"title": "Tidy the garden shed"}))],
                1,
            ),
            NOW,
        )
        .unwrap();
    assert!(edit.ok, "{edit:?}");
    let created = w
        .mac
        .run_command_at(
            base(
                "create_task",
                json!({"title": "Oil the hinges", "description": ""}),
                vec![],
                2,
            ),
            NOW,
        )
        .unwrap();
    assert!(created.ok);
    assert_eq!(task(&w.mac, &made["id"]).title, "Tidy the shed");
    let kept = versions(&w);
    assert_eq!(kept.len(), 2);
    let new = kept.iter().find(|v| v.kind == "new").unwrap();
    assert_eq!(new.value["command"], "create_task");
    // Brought back, the new Task is made now.
    online(
        &w.mac,
        "mac",
        "bring_back_overwritten",
        json!({"id": new.id}),
        NOW,
        vec![],
    );
    let titles: Vec<String> = w
        .mac
        .query_tasks(&Default::default(), 50, None)
        .unwrap()
        .items
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert!(titles.contains(&"Oil the hinges".to_owned()));
    // Without the flag the same read is still refused.
    let refused = w.mac.run_command_at(
        Envelope {
            keep_as_overwritten: false,
            ..base(
                "create_task",
                json!({"title": "Late", "description": ""}),
                vec![],
                3,
            )
        },
        NOW,
    );
    assert_eq!(refused.unwrap_err().code(), "database_restored");
}

#[test]
fn a_change_of_tags_only_read_before_a_restore_is_kept_whole() {
    let w = world();
    let made = new_task(&w, "File the receipts");
    let read = w.mac.feed_last_seq().unwrap();
    w.mac.mark_feed_restored().unwrap();
    // Tags keep no version of their own, so the whole change is kept, to be
    // made again: nothing typed goes without a way back.
    let args = json!({"id": made["id"], "expectedRevision": made["revision"], "tags": ["tax"], "dueDate": null});
    let outcome = w
        .mac
        .run_command_at(
            Envelope {
                command: "update_task_details".into(),
                args: args.clone(),
                read_revision: read,
                client_change_id: "mac:tags-before-restore".into(),
                edited_at: Some(NOW + MINUTE),
                fields: vec![field("tasks", &made["id"], "tag:tax", json!(true))],
                device_name: Some("Synthetic mac".into()),
                keep_as_overwritten: true,
            },
            NOW,
        )
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    assert!(task(&w.mac, &made["id"]).tags.is_empty());
    let kept = versions(&w);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].field, "new");
    assert_eq!(
        kept[0].value,
        json!({"command": "update_task_details", "args": args})
    );
}

/// Not on wasm: the Durable Object's images come through the Worker, which
/// the Worker's own tests cover.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_image_added_before_a_restore_is_still_added_as_it_cannot_conflict() {
    use tasknotes_core::task_images::{StoredImage, sha256_hex};
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    let w = world();
    let made = new_task(&w, "Frame the photo");
    let read = w.mac.feed_last_seq().unwrap();
    w.mac.mark_feed_restored().unwrap();
    let image = |task_id: &str, id: &str| StoredImage {
        id: id.into(),
        task_id: task_id.into(),
        media_type: "image/png".into(),
        size: PNG.len() as i64,
        sha256: sha256_hex(PNG),
    };
    // Refused with `database_restored`, the Mac would rebuild and send it
    // again, for ever, holding up every change behind it.
    let added = w
        .mac
        .run_stored_image(
            image(
                made["id"].as_str().unwrap(),
                "6f1c3a52-0000-4000-8000-000000000001",
            ),
            read,
            "mac:image-before-restore".into(),
        )
        .unwrap();
    assert!(added.ok, "{added:?}");
    assert_eq!(w.mac.list_task_images().unwrap().len(), 1);
    // A Task the Restore took away takes no image: refused, and the Mac
    // tells the person.
    let orphan = w
        .mac
        .run_stored_image(
            image(
                "6f1c3a52-0000-4000-8000-0000000000ff",
                "6f1c3a52-0000-4000-8000-000000000002",
            ),
            read,
            "mac:image-of-a-gone-task".into(),
        )
        .unwrap();
    assert!(!orphan.ok);
    assert_eq!(orphan.error.unwrap().code, "not_found");
}

#[test]
fn ai_interfaces_never_read_overwritten_versions() {
    let w = world();
    let note = online(
        &w.mac,
        "mac",
        "create_note",
        json!({"markdown": "Private draft"}),
        NOW,
        vec![],
    );
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "update_note",
        json!({"id": note["id"], "expectedRevision": note["revision"], "markdown": "Phone draft"}),
        NOW + 5 * MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "markdown",
            json!({"markdown": "Phone draft", "title": "Phone draft"}),
        )],
    );
    device(
        &w.mac,
        "mac",
        "update_note",
        json!({"id": note["id"], "expectedRevision": note["revision"], "markdown": "Mac draft"}),
        read,
        NOW + MINUTE,
        vec![field(
            "notes",
            &note["id"],
            "markdown",
            json!({"markdown": "Mac draft", "title": "Mac draft"}),
        )],
    );
    assert_eq!(versions(&w).len(), 1);
    assert_eq!(
        w.mcp.list_overwritten(true).unwrap_err().code(),
        "desktop_only"
    );
    assert_eq!(
        w.mcp.count_overwritten().unwrap_err().code(),
        "desktop_only"
    );
    for command in [
        "bring_back_overwritten",
        "dismiss_overwritten",
        "undismiss_overwritten",
    ] {
        let outcome = w
            .mcp
            .run_command(Envelope {
                command: command.into(),
                args: json!({"id": versions(&w)[0].id}),
                read_revision: w.mcp.feed_last_seq().unwrap(),
                client_change_id: format!("agent-{command}"),
                ..Envelope::default()
            })
            .unwrap();
        assert_eq!(outcome.error.unwrap().code, "desktop_only");
    }
    assert!(w.mcp.rows_page("overwritten_versions", None, 10).is_err());
}

#[test]
fn bulk_changes_and_settings_follow_the_clock_quietly() {
    let w = world();
    let read = w.mac.feed_last_seq().unwrap();
    online(
        &w.phone,
        "phone",
        "set_view_sort",
        json!({"view": {"kind": "inbox"}, "sort": "newest"}),
        NOW + 5 * MINUTE,
        vec![field(
            "view_sorts",
            &json!("inbox"),
            "sort",
            json!({"sort": "newest", "custom_kept": 0}),
        )],
    );
    let outcome = device(
        &w.mac,
        "mac",
        "set_view_sort",
        json!({"view": {"kind": "inbox"}, "sort": "difficulty"}),
        read,
        NOW + MINUTE,
        vec![field(
            "view_sorts",
            &json!("inbox"),
            "sort",
            json!({"sort": "difficulty", "custom_kept": 0}),
        )],
    );
    assert!(outcome.ok, "{outcome:?}");
    assert!(versions(&w).is_empty());
}
