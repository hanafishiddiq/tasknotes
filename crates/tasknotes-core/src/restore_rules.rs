//! What every Restore keeps, whichever way the restored rows arrived: a
//! file Backup swapped in natively (the live file attached as `live`), or a
//! Snapshot loaded into an Account's database (the live rows set aside in
//! tables named `restore_live_<table>`). The restored rows are in `main`;
//! `live` is the prefix of the live ones: `live.` or `restore_live_`.
//!
//! Owner decisions, 2026-10-30 (ADR 0005 and the glossary's Restore):
//! Audit Entries written since the Backup are kept, a Note private now
//! stays private, a decided Bulk Change stays decided, and no revision
//! number ever names two versions of a row.

use crate::audit::AuditAction;
use crate::db::{Transaction, params};
use crate::tasks::TaskError;

/// Appends every live Audit Entry the restored rows lack, in append order,
/// with its id, hidden from AI if it is hidden from AI now.
pub(crate) fn carry_audit_entries(tx: &Transaction, live: &str) -> Result<(), TaskError> {
    tx.execute(
        &format!(
            "INSERT INTO main.audit_entries
               (id, created_at, interface, action, entity_id, outcome, error_code,
                revision, requested_by, hidden_from_ai, account_id, agent_key)
             SELECT id, created_at, interface, action, entity_id, outcome, error_code,
                    revision, requested_by, {hidden}, account_id, agent_key
             FROM {live}audit_entries AS l
             WHERE NOT EXISTS (SELECT 1 FROM main.audit_entries AS m WHERE m.id = l.id)
             ORDER BY l.sequence",
            hidden =
                crate::privacy::hidden_now_sql(live, "l.hidden_from_ai", "l.action", "l.entity_id"),
        ),
        params![],
    )?;
    Ok(())
}

/// What a restore must not undo, once every Audit Entry is carried over. A
/// row can have left at one restore and come back at this one, so nothing
/// live remembers it.
pub(crate) fn keep_what_must_survive(tx: &Transaction, live: &str) -> Result<(), TaskError> {
    // A client still holding a revision must not overwrite what the person
    // writes next, so a number never names two versions of a row. Whatever
    // this restore replaces retires its number, in a table that outlives
    // restores and holds only numbers really issued: never Audit Entries,
    // where a refused write records whatever the client claimed. A row
    // older than its retired number gets a new one; the newest version keeps
    // its own, so a request waiting on it stays valid.
    tx.execute(
        &format!(
            "INSERT INTO main.retired_revisions (entity_id, revision)
             SELECT entity_id, revision FROM {live}retired_revisions WHERE true
             ON CONFLICT (entity_id) DO UPDATE
               SET revision = max(revision, excluded.revision)"
        ),
        params![],
    )?;
    for table in ["tasks", "notes", "lists", "note_folders"] {
        tx.execute(
            &format!(
                "INSERT INTO main.retired_revisions (entity_id, revision)
                 SELECT l.id, l.revision FROM {live}{table} AS l
                 LEFT JOIN main.{table} AS m ON m.id = l.id
                 WHERE m.id IS NULL OR m.revision <> l.revision
                 ON CONFLICT (entity_id) DO UPDATE
                   SET revision = max(revision, excluded.revision)"
            ),
            params![],
        )?;
        let retired = format!(
            "(SELECT r.revision FROM main.retired_revisions AS r WHERE r.entity_id = {table}.id)"
        );
        tx.execute(
            &format!("UPDATE main.{table} SET revision = 1 + {retired} WHERE revision < {retired}"),
            params![],
        )?;
    }
    // Owner decision, 2026-10-30: a restore can never open a Note to AI. A
    // Note private now stays private. One absent from live may have been
    // made private before it left; the entries do not say which way the
    // last change went, so any change of privacy keeps it private, and the
    // person can share it again.
    tx.execute(
        &format!(
            "UPDATE main.notes SET exclude_from_ai = 1
             WHERE id IN (SELECT id FROM {live}notes WHERE exclude_from_ai = 1)
                OR (id NOT IN (SELECT id FROM {live}notes)
                    AND id IN (SELECT entity_id FROM main.audit_entries WHERE action = ?1))"
        ),
        params![AuditAction::NotePrivacy.as_str()],
    )?;
    // Owner decision, 2026-10-30: a person's decision stands. From the live
    // request when there is one, else from its last Audit Entry.
    tx.execute(
        &format!(
            "UPDATE main.bulk_requests
             SET (status, decided_at) = (SELECT l.status, l.decided_at
                                         FROM {live}bulk_requests AS l
                                         WHERE l.id = bulk_requests.id)
             WHERE status = 'pending'
               AND EXISTS (SELECT 1 FROM {live}bulk_requests AS l
                           WHERE l.id = bulk_requests.id AND l.status <> 'pending')"
        ),
        params![],
    )?;
    // Decided by the person, in the Mac app or on the website.
    let own = crate::audit::Interface::persons_own_sql();
    tx.execute(
        &format!(
            "UPDATE main.bulk_requests
         SET (status, decided_at) = (
           SELECT CASE WHEN a.action = ?1 THEN 'declined'
                       WHEN a.outcome = 'applied' THEN 'applied'
                       ELSE 'stale' END,
                  a.created_at
           FROM main.audit_entries AS a
           WHERE a.entity_id = bulk_requests.id AND a.action IN (?1, ?2)
             AND a.interface IN {own}
           ORDER BY a.sequence DESC LIMIT 1)
         WHERE status = 'pending'
           AND EXISTS (SELECT 1 FROM main.audit_entries AS a
                       WHERE a.entity_id = bulk_requests.id AND a.action IN (?1, ?2)
                         AND a.interface IN {own})"
        ),
        params![
            AuditAction::BulkDecline.as_str(),
            AuditAction::BulkApprove.as_str()
        ],
    )?;
    Ok(())
}
