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
