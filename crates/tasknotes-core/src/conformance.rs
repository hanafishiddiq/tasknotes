//! One scenario, run on both storage backends (ADR 0015, Ticket 01): the
//! native suite runs it on a file (`tests/conformance.rs`) and the Miniflare
//! harness runs it inside a Durable Object (`crates/tasknotes-do-harness`).
//! Both must give the same report, line for line.
//!
//! The report holds no ids and no clock readings, only what the person
//! would see, so the two runs can be compared as text. It covers what the
//! Step 0 rules are about: transactions that roll back, Bulk Change
//! rehearsals, deferred keys, integers, more than 100 bound values, accent-
//! folded search with snippets, and Removed names longer than a LIKE pattern.
//! Synthetic data only.

use serde_json::{Value, json};

use crate::bulk::BulkAction;
use crate::commands::{Envelope, FeedRead};
use crate::notes::{CreateNote, NoteQuery};
use crate::organization::UpdateTaskDetails;
use crate::removed::SetRemoved;
use crate::search::TaskQuery;
use crate::subtasks::AddSubtask;
use crate::tasks::{
    ChangeTask, CreateList, CreateTask, SetListRemoved, TaskError, TaskStore, UpdateTask,
};

/// Runs the scenario. `desktop` and `mcp` are two stores on one database,
/// for the Desktop and MCP interfaces.
pub fn run(desktop: &TaskStore, mcp: &TaskStore) -> Result<Vec<(String, Value)>, TaskError> {
    let mut report: Vec<(String, Value)> = Vec::new();
    let mut note = |key: &str, value: Value| report.push((key.to_owned(), value));

    note("schema_version", json!(desktop.schema_version()?));
    note("schema", json!(desktop.schema_objects()?));
    note("integers", desktop.integer_binding()?);

    // Writes, and integers read back as integers (rule 4).
    let errands = desktop.create_list(CreateList {
        name: "Errands".into(),
    })?;
    let task = |title: &str| CreateTask {
        title: title.into(),
        description: "Synthetic".into(),
    };
    let beans = desktop.create_task_in_list(task("Buy café beans"), Some(&errands.id))?;
    let card = desktop.create_task_in_list(task("Renew library card"), Some(&errands.id))?;
    let started = desktop.change_task(ChangeTask {
        id: beans.id.clone(),
        expected_revision: beans.revision,
        status: Some(crate::tasks::WorkStatus::InProgress),
        priority: None,
        progress: Some(40),
        difficulty: None,
        wont_do: None,
    })?;
    note(
        "progress",
        json!([started.progress, started.revision, started.status]),
    );

    // A refused write changes nothing and leaves a rejected Audit Entry.
    let stale = desktop.update_task(UpdateTask {
        id: card.id.clone(),
        title: "Renew the library card".into(),
        description: String::new(),
        expected_revision: card.revision + 7,
    });
    note("stale_update", json!(stale.err().map(|e| e.code())));
    note(
        "card_after_refusal",
        json!(desktop.get_task(&card.id)?.map(|t| (t.title, t.revision))),
    );
    let audit = desktop.list_audit_entries(None, 100, None)?;
    note(
        "audit",
        json!(
            audit
                .items
                .iter()
                .map(|entry| format!("{} {}", entry.action.as_str(), entry.outcome.as_str()))
                .collect::<Vec<_>>()
        ),
    );

    // Tags, and a Tag respelled across Tasks: keys deferred (rule 1).
    let tagged = desktop.update_task_details(UpdateTaskDetails {
        id: card.id.clone(),
        expected_revision: card.revision,
        tags: vec!["admin".into(), "Town".into()],
        due_date: Some("2026-12-31".into()),
    })?;
    let beans_now = desktop.get_task(&beans.id)?.ok_or(TaskError::NotFound)?;
    let respelled = desktop.update_task_details(UpdateTaskDetails {
        id: beans_now.id.clone(),
        expected_revision: beans_now.revision,
        tags: vec!["Admin".into()],
        due_date: None,
    })?;
    // Respelled on a Task that holds it: the Tag's name is the key its
    // Tasks point at, so both change under deferred keys.
    let card_now = desktop.get_task(&card.id)?.ok_or(TaskError::NotFound)?;
    desktop.update_task_details(UpdateTaskDetails {
        id: card_now.id.clone(),
        expected_revision: card_now.revision,
        tags: vec!["ADMIN".into(), "Town".into()],
        due_date: card_now.due_date.clone(),
    })?;
    let beans_now = desktop.get_task(&beans.id)?.ok_or(TaskError::NotFound)?;
    let card_now = desktop.get_task(&card.id)?.ok_or(TaskError::NotFound)?;
    note(
        "respelled_everywhere",
        json!([beans_now.tags, beans_now.revision]),
    );
    note(
        "tags",
        json!([
            tagged.tags,
            respelled.tags,
            card_now.tags,
            card_now.due_date
        ]),
    );

    // More than 100 Tasks in one page's worth of reads: every IN list is
    // chunked under the 100-parameter limit.
    let bulk_list = desktop.create_list(CreateList {
        name: "Many".into(),
    })?;
    let mut many = Vec::new();
    for i in 0..130 {
        let made =
            desktop.create_task_in_list(task(&format!("Synthetic {i:03}")), Some(&bulk_list.id))?;
        if i % 2 == 0 {
            desktop.update_task_details(UpdateTaskDetails {
                id: made.id.clone(),
                expected_revision: made.revision,
                tags: vec!["batch".into()],
                due_date: None,
            })?;
        }
        many.push(made.id);
    }
    let first = desktop.list_tasks(100, None)?;
    let rest = desktop.list_tasks(100, first.next_cursor.as_deref())?;
    note(
        "pages",
        json!([
            first.items.len(),
            rest.items.len(),
            first
                .items
                .iter()
                .chain(&rest.items)
                .filter(|t| t.tags == ["batch"])
                .count()
        ]),
    );

    // Search: accents fold, prefixes match, Notes get snippets.
    let found = desktop.query_tasks(
        &TaskQuery {
            text: "cafe".into(),
            ..TaskQuery::default()
        },
        10,
        None,
    )?;
    note(
        "task_search",
        json!(
            found
                .items
                .iter()
                .map(|t| t.title.clone())
                .collect::<Vec<_>>()
        ),
    );
    desktop.create_note(CreateNote {
        markdown: "# Dessert\n\nA crème brûlée after the café, then the long walk home.".into(),
        folder_id: None,
    })?;
    let notes = desktop.query_notes(
        &NoteQuery {
            text: "creme bru".into(),
            ..NoteQuery::default()
        },
        10,
        None,
    )?;
    note(
        "note_search",
        json!(
            notes
                .items
                .iter()
                .map(|n| (n.title.clone(), n.snippet.clone()))
                .collect::<Vec<_>>()
        ),
    );

    // Subtasks, counted through the chunked hydration.
    for text in ["Find the card", "Fill the form", "Take a photo"] {
        desktop.add_subtask(AddSubtask {
            task_id: card.id.clone(),
            text: text.into(),
        })?;
    }
    note(
        "subtasks",
        json!(
            desktop
                .list_subtasks(&card.id)?
                .into_iter()
                .map(|s| s.text)
                .collect::<Vec<_>>()
        ),
    );

    // Also In.
    let home = desktop.create_list(CreateList {
        name: "Home".into(),
    })?;
    let card_now = desktop.get_task(&card.id)?.ok_or(TaskError::NotFound)?;
    let shown = desktop.show_task_in(crate::also_in::ShowTaskIn {
        id: card_now.id.clone(),
        expected_revision: card_now.revision,
        list_id: home.id.clone(),
    })?;
    note("also_in", json!(shown.also_in.len()));

    // A Bulk Change asked by MCP is rehearsed (rolled back), then approved.
    let asked = mcp.request_bulk(BulkAction::RemoveTasks, many[..3].to_vec())?;
    let still_there = many[..3]
        .iter()
        .filter_map(|id| desktop.get_task(id).ok().flatten())
        .filter(|t| !t.removed)
        .count();
    note(
        "bulk_requested",
        json!([
            asked.items.len(),
            still_there,
            desktop.count_pending_bulk_requests()?
        ]),
    );
    let applied = desktop.approve_bulk_request(&asked.request.id)?;
    let removed_now = many[..3]
        .iter()
        .filter_map(|id| desktop.get_task(id).ok().flatten())
        .filter(|t| t.removed)
        .count();
    note("bulk_applied", json!([applied.status, removed_now]));

    // A write that fails part way leaves nothing behind.
    let gone = desktop.create_list(CreateList {
        name: "Gone".into(),
    })?;
    desktop.set_list_removed(SetListRemoved {
        id: gone.id.clone(),
        expected_revision: gone.revision,
        removed: true,
    })?;
    let into_removed = desktop.create_task_in_list(task("Should not exist"), Some(&gone.id));
    note(
        "into_removed_list",
        json!(into_removed.err().map(|e| e.code())),
    );

    // Removed names match a word longer than a LIKE pattern (rule 3).
    let word = "Synthetictestingwordthatislongerthanfiftybytesforsure";
    let archive = desktop.create_list(CreateList {
        name: format!("Archive {word}"),
    })?;
    desktop.set_list_removed(SetListRemoved {
        id: archive.id.clone(),
        expected_revision: archive.revision,
        removed: true,
    })?;
    let in_removed = desktop.list_removed(&word.to_lowercase(), 100, None)?;
    note(
        "removed_long_word",
        json!(
            in_removed
                .items
                .iter()
                .map(|i| i.title.clone())
                .collect::<Vec<_>>()
        ),
    );
    let card_now = desktop.get_task(&card.id)?.ok_or(TaskError::NotFound)?;
    desktop.set_task_removed(SetRemoved {
        id: card_now.id.clone(),
        expected_revision: card_now.revision,
        removed: true,
    })?;
    note(
        "removed_count",
        json!(desktop.list_removed("", 100, None)?.items.len()),
    );

    commands(desktop, mcp, &mut note)?;
    Ok(report)
}

/// Command envelopes and the change feed (ADR 0016): each command is one
/// transaction holding the core's own writes, the feed has no gaps, a
/// repeated change is answered from the first result, and readers from
/// before a Restore are told to resync.
fn commands(
    desktop: &TaskStore,
    mcp: &TaskStore,
    note: &mut impl FnMut(&str, Value),
) -> Result<(), TaskError> {
    let send = |store: &TaskStore, command: &str, args: Value, id: &str| {
        let read_revision = store.feed_last_seq()?;
        store.run_command(Envelope {
            command: command.into(),
            args,
            read_revision,
            client_change_id: id.into(),
            ..Default::default()
        })
    };
    // Writes made outside a command, as the desktop makes today, are not fed.
    note("feed_before_commands", json!(desktop.feed_last_seq()?));

    let create = json!({"title": "Commanded", "description": ""});
    let made = send(desktop, "create_task", create.clone(), "conformance-1")?;
    let again = send(desktop, "create_task", create, "conformance-1")?;
    note(
        "command_once",
        json!([
            made.ok,
            made.seq,
            again.replayed,
            again.seq,
            again.result == made.result
        ]),
    );
    let made = made.result.ok_or(TaskError::NotFound)?;

    // A refusal by the core: its rejected Audit Entry is kept and fed.
    let stale = send(
        mcp,
        "change_task",
        json!({"id": made["id"], "expectedRevision": 99, "progress": 10}),
        "conformance-2",
    )?;
    note(
        "command_refused",
        json!([stale.ok, stale.error.map(|e| e.code), stale.seq]),
    );

    // Several core writes in one command: a Tag respelled under deferred
    // keys, then a Bulk Change rehearsed by MCP and approved.
    let tagged = send(
        desktop,
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": made["revision"], "tags": ["errand"], "dueDate": null}),
        "conformance-3",
    )?;
    let tagged = tagged.result.ok_or(TaskError::NotFound)?;
    let respelled = send(
        desktop,
        "update_task_details",
        json!({"id": made["id"], "expectedRevision": tagged["revision"], "tags": ["ERRAND"], "dueDate": null}),
        "conformance-4",
    )?;
    let asked = send(
        mcp,
        "request_bulk",
        json!({"action": {"action": "remove_tasks"}, "ids": [made["id"]]}),
        "conformance-5",
    )?;
    let request = asked
        .result
        .as_ref()
        .map(|r| r["request"]["id"].clone())
        .ok_or(TaskError::NotFound)?;
    let approved = send(
        desktop,
        "approve_bulk_request",
        json!({"id": request}),
        "conformance-6",
    )?;
    note(
        "command_writes",
        json!([
            respelled.ok,
            respelled.seq,
            asked.ok,
            asked.seq,
            approved.ok,
            approved.seq
        ]),
    );

    let FeedRead::Entries { entries, last_seq } = desktop.feed_after(0, 100)? else {
        return Err(TaskError::InvalidFeedPosition);
    };
    let summary: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let mut tables: Vec<String> = entry
                .rows
                .iter()
                .map(|row| {
                    let state = if row.row.is_some() { "" } else { " gone" };
                    format!("{}{state}", row.table)
                })
                .collect();
            tables.sort();
            json!([entry.seq, entry.command, entry.interface, tables])
        })
        .collect();
    note("feed", json!({"last_seq": last_seq, "entries": summary}));
    let created = entries
        .first()
        .and_then(|e| e.rows.iter().find(|r| r.table == "tasks"))
        .and_then(|r| r.row.clone())
        .ok_or(TaskError::NotFound)?;
    note(
        "feed_task_row",
        json!([
            created["title"],
            created["revision"],
            created["progress"],
            created["status"]
        ]),
    );
    let page = match desktop.feed_after(2, 2)? {
        FeedRead::Entries { entries, .. } => entries.iter().map(|e| e.seq).collect(),
        FeedRead::Resync { .. } => Vec::new(),
    };
    note("feed_page", json!(page));

    // A Restore: every reader before it resyncs, every command read before
    // it is refused, and nothing it refused was written.
    let restored = desktop.mark_feed_restored()?;
    let before = matches!(desktop.feed_after(0, 10)?, FeedRead::Resync { .. });
    let refused = desktop
        .run_command(Envelope {
            command: "create_task".into(),
            args: json!({"title": "Too late", "description": ""}),
            read_revision: restored - 1,
            client_change_id: "conformance-7".into(),
            ..Default::default()
        })
        .err()
        .map(|e| e.code());
    note(
        "restored",
        json!([restored, before, refused, desktop.feed_last_seq()?]),
    );
    let coverage = desktop.feed_coverage()?;
    note(
        "feed_coverage",
        json!([
            coverage.fed.len(),
            coverage.unclassified,
            coverage.missing_triggers
        ]),
    );
    offline_edits(desktop, mcp, note)
}

/// Edits made while Offline (ADR 0021, Ticket 07): each field is decided
/// by the clock, the value that lost kept as an Overwritten Version. Two
/// devices are told apart by their change ids, as on the Account; the
/// Account's own time is given, so both runs read the same clock.
fn offline_edits(
    desktop: &TaskStore,
    mcp: &TaskStore,
    note: &mut impl FnMut(&str, Value),
) -> Result<(), TaskError> {
    use crate::overwritten::FieldEdit;
    use std::cell::Cell;
    const T: i64 = 1_800_000_000_000;
    const M: i64 = 60_000;
    let n = Cell::new(0);
    let edit = |device: &str,
                command: &str,
                args: Value,
                read: i64,
                at: i64,
                fields: Vec<(&str, &Value, &str, Value)>,
                keep: bool| {
        n.set(n.get() + 1);
        desktop.run_command_at(
            Envelope {
                command: command.into(),
                args,
                read_revision: read,
                client_change_id: format!("{device}:offline-{}", n.get()),
                edited_at: Some(at),
                fields: fields
                    .into_iter()
                    .map(|(table, id, field, value)| FieldEdit {
                        table: table.into(),
                        key: json!([id]),
                        field: field.into(),
                        value,
                    })
                    .collect(),
                device_name: Some(format!("Synthetic {device}")),
                keep_as_overwritten: keep,
            },
            T,
        )
    };
    let result = |outcome: crate::commands::Outcome| outcome.result.ok_or(TaskError::NotFound);
    // Notices without their ids, which the report never holds.
    let told = |outcome: &crate::commands::Outcome| {
        json!(
            outcome
                .notices
                .iter()
                .map(|notice| {
                    let mut notice = json!(notice);
                    if let Some(fields) = notice.as_object_mut() {
                        fields.remove("id");
                    }
                    notice
                })
                .collect::<Vec<_>>()
        )
    };
    let read = || desktop.feed_last_seq();
    let shown = |id: &Value| {
        desktop
            .get_task(id.as_str().unwrap_or_default())?
            .ok_or(TaskError::NotFound)
    };
    let kept = || -> Result<Value, TaskError> {
        Ok(json!(
            desktop
                .list_overwritten(false)?
                .iter()
                .map(|v| json!([v.kind, v.field, v.value, v.writer_name, v.edited_at - T]))
                .collect::<Vec<_>>()
        ))
    };

    let task = result(edit(
        "mac",
        "create_task",
        json!({"title": "Plan the trip", "description": "Synthetic"}),
        read()?,
        T,
        vec![],
        false,
    )?)?;
    let id = &task["id"];
    let before = read()?;
    // Different fields: both apply.
    edit(
        "phone",
        "change_task",
        json!({"id": id, "expectedRevision": task["revision"], "priority": "high"}),
        before,
        T + M,
        vec![("tasks", id, "priority", json!({"priority": "high"}))],
        false,
    )?;
    let renamed = edit(
        "mac",
        "update_task",
        json!({"id": id, "expectedRevision": task["revision"], "title": "Plan the train trip", "description": "Synthetic"}),
        before,
        T + 2 * M,
        vec![(
            "tasks",
            id,
            "title",
            json!({"title": "Plan the train trip"}),
        )],
        false,
    )?;
    let now = shown(id)?;
    note(
        "offline_fields",
        json!([renamed.ok, now.title, now.priority, kept()?]),
    );

    // The same field: made later wins, made earlier but arriving later
    // loses; both keep the other value.
    let before = read()?;
    let at = |at, title: &str, device: &str| {
        edit(
            device,
            "update_task",
            json!({"id": id, "expectedRevision": now.revision, "title": title, "description": "Synthetic"}),
            before,
            at,
            vec![("tasks", id, "title", json!({"title": title}))],
            false,
        )
    };
    at(T + 4 * M, "Plan the trip by train", "phone")?;
    let late = at(T + 3 * M, "Plan the trip (plane)", "mac")?;
    note(
        "offline_clock",
        json!([late.ok, told(&late), shown(id)?.title, kept()?]),
    );
    // A tie: the one that reached the Account first stays.
    let before = read()?;
    let now = shown(id)?;
    for (device, priority) in [("phone", "low"), ("mac", "very_high")] {
        edit(
            device,
            "change_task",
            json!({"id": id, "expectedRevision": now.revision, "priority": priority}),
            before,
            T + 5 * M,
            vec![("tasks", id, "priority", json!({"priority": priority}))],
            false,
        )?;
    }
    note("offline_tie", json!(shown(id)?.priority));

    // Tags merge one by one and keep no version.
    let before = read()?;
    let now = shown(id)?;
    for (device, tags, change) in [
        ("phone", json!(["train"]), ("tag:train", true)),
        ("mac", json!(["paper"]), ("tag:paper", true)),
    ] {
        edit(
            device,
            "update_task_details",
            json!({"id": id, "expectedRevision": now.revision, "tags": tags, "dueDate": null}),
            before,
            T + 6 * M,
            vec![("tasks", id, change.0, json!(change.1))],
            false,
        )?;
    }
    let mut tags = shown(id)?.tags;
    tags.sort();
    note(
        "offline_tags",
        json!([tags, kept()?.as_array().map(Vec::len)]),
    );

    // A Note body is kept whole; a Note made private stays private.
    let made = result(edit(
        "mac",
        "create_note",
        json!({"markdown": "Packing"}),
        read()?,
        T,
        vec![],
        false,
    )?)?;
    let nid = &made["id"];
    let before = read()?;
    for (device, text, at) in [
        ("phone", "Packing\n- socks", 8),
        ("mac", "Packing\n- tent", 7),
    ] {
        edit(
            device,
            "update_note",
            json!({"id": nid, "expectedRevision": made["revision"], "markdown": text}),
            before,
            T + at * M,
            vec![(
                "notes",
                nid,
                "markdown",
                json!({"markdown": text, "title": "Packing"}),
            )],
            false,
        )?;
    }
    let body = desktop
        .get_note(nid.as_str().unwrap_or_default())?
        .ok_or(TaskError::NotFound)?;
    let before = read()?;
    edit(
        "phone",
        "set_note_exclude_from_ai",
        json!({"id": nid, "excludeFromAi": true}),
        before,
        T + 9 * M,
        vec![("notes", nid, "private", json!({"exclude_from_ai": 1}))],
        false,
    )?;
    let opened = edit(
        "mac",
        "set_note_exclude_from_ai",
        json!({"id": nid, "excludeFromAi": false}),
        before,
        T + 10 * M,
        vec![("notes", nid, "private", json!({"exclude_from_ai": 0}))],
        false,
    )?;
    let note_now = desktop
        .get_note(nid.as_str().unwrap_or_default())?
        .ok_or(TaskError::NotFound)?;
    note(
        "offline_note",
        json!([body.markdown, opened.ok, note_now.exclude_from_ai, kept()?]),
    );

    // Claude and the CLI keep the revision check.
    let stale = mcp.run_command(Envelope {
        command: "change_task".into(),
        args: json!({"id": id, "expectedRevision": task["revision"], "progress": 10}),
        read_revision: mcp.feed_last_seq()?,
        client_change_id: "conformance-offline-ai".into(),
        ..Default::default()
    })?;
    note("offline_ai_refused", json!(stale.error.map(|e| e.code)));

    // An edit to a Task removed elsewhere applies inside Removed.
    let now = shown(id)?;
    let before = read()?;
    edit(
        "phone",
        "set_task_removed",
        json!({"id": id, "expectedRevision": now.revision, "removed": true}),
        before,
        T + 11 * M,
        vec![("tasks", id, "removed", json!({"removed_at": T}))],
        false,
    )?;
    let inside = edit(
        "mac",
        "update_task",
        json!({"id": id, "expectedRevision": now.revision, "title": "Plan the trip, finally", "description": "Synthetic"}),
        before,
        T + 12 * M,
        vec![(
            "tasks",
            id,
            "title",
            json!({"title": "Plan the trip, finally"}),
        )],
        false,
    )?;
    let now = shown(id)?;
    note(
        "offline_removed",
        json!([inside.ok, told(&inside), now.title, now.removed]),
    );

    // A List made with a name taken meanwhile is numbered.
    let before = read()?;
    edit(
        "phone",
        "create_list",
        json!({"name": "Trips"}),
        before,
        T + 13 * M,
        vec![],
        false,
    )?;
    let clash = edit(
        "mac",
        "create_list",
        json!({"name": "Trips"}),
        before,
        T + 14 * M,
        vec![],
        false,
    )?;
    note(
        "offline_name",
        json!([told(&clash), clash.result.map(|l| l["name"].clone())]),
    );

    // Bring back, dismiss and show again; Claude never reads them.
    let versions = desktop.list_overwritten(false)?;
    let first = versions
        .iter()
        .find(|v| v.field == "title")
        .ok_or(TaskError::OverwrittenNotFound)?;
    let before_back = desktop.count_overwritten()?;
    let back = edit(
        "mac",
        "bring_back_overwritten",
        json!({"id": first.id}),
        read()?,
        T + 15 * M,
        vec![],
        false,
    )?;
    let other = versions
        .iter()
        .find(|v| v.field == "priority")
        .ok_or(TaskError::OverwrittenNotFound)?;
    let dismissed = edit(
        "mac",
        "dismiss_overwritten",
        json!({"id": other.id}),
        read()?,
        T + 16 * M,
        vec![],
        false,
    )?;
    let hidden = desktop.count_overwritten()?;
    edit(
        "mac",
        "undismiss_overwritten",
        json!({"id": other.id}),
        read()?,
        T + 17 * M,
        vec![],
        false,
    )?;
    note(
        "offline_bring_back",
        json!([
            before_back,
            back.ok,
            shown(id)?.title,
            dismissed.ok,
            hidden,
            desktop.count_overwritten()?,
            mcp.list_overwritten(true).err().map(|e| e.code())
        ]),
    );

    // A Restore: a change read before it is kept as a version instead.
    let before = read()?;
    desktop.mark_feed_restored()?;
    let now = shown(id)?;
    let restored = edit(
        "mac",
        "update_task",
        json!({"id": id, "expectedRevision": now.revision, "title": "Read before the Restore", "description": "Synthetic"}),
        before,
        T + 18 * M,
        vec![(
            "tasks",
            id,
            "title",
            json!({"title": "Read before the Restore"}),
        )],
        true,
    )?;
    note(
        "offline_restore",
        json!([
            restored.ok,
            told(&restored),
            shown(id)?.title,
            desktop.count_overwritten()?
        ]),
    );
    Ok(())
}

/// The report as text, one `key: value` per line.
pub fn render(report: &[(String, Value)]) -> String {
    report
        .iter()
        .map(|(key, value)| format!("{key}: {value}\n"))
        .collect()
}

impl TaskStore {
    fn schema_version(&self) -> Result<i64, TaskError> {
        Ok(crate::db::schema_version(&*self.connect()?)?)
    }

    /// Rule 4: an integer binds as an integer, exactly, even where column
    /// affinity cannot repair a REAL (`typeof`, text, past 2^53).
    fn integer_binding(&self) -> Result<Value, TaskError> {
        let conn = self.connect()?;
        let big: i64 = 9_007_199_254_740_993;
        let row = conn.query_row(
            "SELECT typeof(?1), ?1 || '', ?1 / 2, CAST(?2 AS TEXT), ?2 - 1 = 9007199254740992",
            crate::db::params![7_i64, big],
            |row| {
                Ok(json!([
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                ]))
            },
        )?;
        Ok(row)
    }

    /// Every table, index, trigger and view, by type and name, without the
    /// host's own (`sqlite_*`, Cloudflare's `_cf_*`, Miniflare's).
    fn schema_objects(&self) -> Result<Vec<String>, TaskError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT type || ' ' || name FROM sqlite_master
             WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\'
               AND name NOT LIKE '\\_cf\\_%' ESCAPE '\\'
               AND name NOT LIKE '\\_\\_miniflare%' ESCAPE '\\'
             ORDER BY type, name",
        )?;
        let names = stmt
            .query_map((), |row| row.get(0))?
            .collect::<crate::db::Result<Vec<String>>>()?;
        Ok(names)
    }
}
