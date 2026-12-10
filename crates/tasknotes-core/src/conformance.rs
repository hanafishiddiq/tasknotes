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
