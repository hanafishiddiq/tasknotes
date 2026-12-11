//! Batch 6, Ticket 01 (ADR 0017, 0018): the website is an interface of its
//! own, `web`, with the rights of the person's own window, and every Audit
//! Entry names the Account that acted (schema v33). Synthetic data only.

mod support;
use support::*;

use tasknotes_core::audit::{AuditAction, AuditEntry};
use tasknotes_core::bulk::{BulkAction, BulkRequestStatus};
use tasknotes_core::notes::CreateNote;
use tasknotes_core::privacy::SetNoteExcludeFromAi;
use tasknotes_core::tasks::{CreateTask, Task, TaskError, TaskStore, UpdateTask};

const ACCOUNT: &str = "acct_synthetic-01";

fn task(store: &TaskStore, title: &str) -> Task {
    store
        .create_task(CreateTask {
            title: title.into(),
            description: String::new(),
        })
        .unwrap()
}

fn audit(store: &TaskStore) -> Vec<AuditEntry> {
    store.list_audit_entries(None, 100, None).unwrap().items
}

#[test]
fn the_website_is_its_own_interface_with_the_windows_rights() {
    let db = TestDb::new();
    let web = open_as(&db, Interface::Web).unwrap();
    assert!(Interface::Web.may_restore());
    assert_eq!(Interface::Web.as_str(), "web");
    let made = task(&web, "Synthetic from the browser");
    let entry = audit(&web).remove(0);
    assert_eq!(
        (entry.interface, entry.action, entry.entity_id.as_str()),
        (Interface::Web, AuditAction::TaskCreate, made.id.as_str())
    );
    // A private Note is the person's own, so the website sees it.
    let note = web
        .create_note(CreateNote {
            markdown: "# Synthetic diary".into(),
            folder_id: None,
        })
        .unwrap();
    web.set_note_exclude_from_ai(SetNoteExcludeFromAi {
        id: note.id.clone(),
        exclude_from_ai: true,
    })
    .unwrap();
    assert!(web.get_note(&note.id).unwrap().is_some());
    assert!(
        open_as(&db, Interface::Mcp)
            .unwrap()
            .get_note(&note.id)
            .unwrap()
            .is_none()
    );
    // An AI agent's Bulk Change is approved from the website too.
    let doomed = task(&web, "Synthetic doomed");
    let requested = open_as(&db, Interface::Mcp)
        .unwrap()
        .request_bulk(BulkAction::RemoveTasks, vec![doomed.id.clone()])
        .unwrap()
        .request;
    let approved = web.approve_bulk_request(&requested.id).unwrap();
    assert_eq!(approved.status, BulkRequestStatus::Applied);
    let applied = audit(&web)
        .into_iter()
        .find(|e| e.action == AuditAction::TaskRemove)
        .unwrap();
    assert_eq!(
        (applied.interface, applied.requested_by),
        (Interface::Web, Some(Interface::Mcp))
    );
}

#[test]
fn every_audit_entry_names_the_account_that_acted() {
    let db = TestDb::new();
    let alone = open(&db).unwrap();
    let first = task(&alone, "Synthetic on a file");
    let signed_in = open_as(&db, Interface::Web)
        .unwrap()
        .acting_account(ACCOUNT)
        .unwrap();
    assert_eq!(signed_in.account(), Some(ACCOUNT));
    let renamed = signed_in
        .update_task(UpdateTask {
            id: first.id.clone(),
            title: "Synthetic renamed".into(),
            description: String::new(),
            expected_revision: first.revision,
        })
        .unwrap();
    // A refusal names the Account too.
    let stale = signed_in.update_task(UpdateTask {
        id: first.id.clone(),
        title: "Synthetic stale".into(),
        description: String::new(),
        expected_revision: first.revision,
    });
    assert!(matches!(stale, Err(TaskError::RevisionConflict)));
    let entries = audit(&alone);
    let accounts: Vec<(AuditAction, Option<&str>)> = entries
        .iter()
        .map(|e| (e.action, e.account_id.as_deref()))
        .collect();
    assert_eq!(
        accounts,
        [
            (AuditAction::TaskUpdate, Some(ACCOUNT)),
            (AuditAction::TaskUpdate, Some(ACCOUNT)),
            (AuditAction::TaskCreate, None),
        ]
    );
    assert_eq!(entries[1].revision, Some(renamed.revision));
    for bad in ["", "has space", "a/b", &"x".repeat(65)] {
        assert!(
            matches!(
                open(&db).unwrap().acting_account(bad),
                Err(TaskError::InvalidAccountId)
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn a_restore_by_the_website_names_its_account() {
    let db = TestDb::new();
    let web = open_as(&db, Interface::Web)
        .unwrap()
        .acting_account(ACCOUNT)
        .unwrap();
    task(&web, "Synthetic kept");
    let snapshot = open(&db).unwrap().take_snapshot().unwrap();
    task(&web, "Synthetic since");
    web.restore_snapshot(&snapshot, "manual-1").unwrap();
    let restore = audit(&web).remove(0);
    assert_eq!(
        (
            restore.action,
            restore.interface,
            restore.account_id.as_deref()
        ),
        (AuditAction::BackupRestore, Interface::Web, Some(ACCOUNT))
    );
    // Entries carried over keep their Account.
    assert!(
        audit(&web)[1..]
            .iter()
            .all(|e| e.account_id.as_deref() == Some(ACCOUNT))
    );
}

/// Review finding, 2026-12-11: a restore read Bulk Change decisions only
/// from the desktop's Audit Entries, so one decided on the website could
/// come back as waiting when its live row was gone.
#[test]
fn a_bulk_change_decided_on_the_website_stays_decided_through_restores() {
    let db = TestDb::new();
    let desktop = open(&db).unwrap();
    let web = open_as(&db, Interface::Web).unwrap();
    let before_request = desktop.take_snapshot().unwrap();
    let doomed = task(&web, "Synthetic doomed");
    let requested = open_as(&db, Interface::Mcp)
        .unwrap()
        .request_bulk(BulkAction::RemoveTasks, vec![doomed.id.clone()])
        .unwrap()
        .request;
    let while_pending = desktop.take_snapshot().unwrap();
    web.approve_bulk_request(&requested.id).unwrap();
    // The first restore takes the request's live row away; the second
    // brings it back as the Snapshot had it, waiting.
    web.restore_snapshot(&before_request, "manual-1").unwrap();
    let web = open_as(&db, Interface::Web).unwrap();
    web.restore_snapshot(&while_pending, "manual-2").unwrap();
    let after = open(&db).unwrap().bulk_request(&requested.id).unwrap();
    assert_eq!(after.status, BulkRequestStatus::Applied);
}

#[test]
fn only_the_persons_own_windows_read_every_row_and_the_feed() {
    let db = TestDb::new();
    let desktop = open(&db).unwrap();
    task(&desktop, "Synthetic row");
    for interface in [Interface::Desktop, Interface::Web] {
        let own = open_as(&db, interface).unwrap();
        assert!(own.rows_page("tasks", None, 10).is_ok());
        assert!(own.feed_after(0, 10).is_ok());
    }
    for interface in [Interface::Cli, Interface::Mcp] {
        let ai = open_as(&db, interface).unwrap();
        assert!(matches!(
            ai.rows_page("notes", None, 10),
            Err(TaskError::DesktopOnly)
        ));
        assert!(matches!(ai.feed_after(0, 10), Err(TaskError::DesktopOnly)));
    }
}

/// Batch 6, Ticket 02 (ADR 0018): an AI change names the Agent Key it came
/// through, beside the Account and the interface.
#[test]
fn an_ai_change_names_the_agent_key_it_came_through() {
    let db = TestDb::new();
    let before = open(&db).unwrap().take_snapshot().unwrap();
    let agent = open_as(&db, Interface::Mcp)
        .unwrap()
        .acting_account(ACCOUNT)
        .unwrap()
        .acting_key("Claude on the phone")
        .unwrap();
    let made = task(&agent, "Synthetic by an agent");
    let desktop = open(&db).unwrap();
    let entry = audit(&desktop).remove(0);
    assert_eq!(entry.entity_id, made.id);
    assert_eq!(
        (
            entry.interface,
            entry.account_id.as_deref(),
            entry.agent_key.as_deref()
        ),
        (Interface::Mcp, Some(ACCOUNT), Some("Claude on the phone"))
    );

    // A restore keeps the entries since its Snapshot as they were.
    desktop.restore_snapshot(&before, "manual-before").unwrap();
    let kept = audit(&open(&db).unwrap())
        .into_iter()
        .find(|entry| entry.entity_id == made.id)
        .unwrap();
    assert_eq!(kept.agent_key.as_deref(), Some("Claude on the phone"));
    let desktop = open(&db).unwrap();

    // The person's own windows act without a key, and may not claim one.
    task(&desktop, "Synthetic by hand");
    assert_eq!(audit(&desktop).remove(0).agent_key, None);
    for interface in [Interface::Desktop, Interface::Web] {
        assert!(matches!(
            open_as(&db, interface).unwrap().acting_key("Claude"),
            Err(TaskError::InvalidAgentKey)
        ));
    }
    for bad in ["", &"k".repeat(61)] {
        assert!(matches!(
            open_as(&db, Interface::Cli).unwrap().acting_key(bad),
            Err(TaskError::InvalidAgentKey)
        ));
    }
}
