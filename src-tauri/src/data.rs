//! Backups, restore and export for the desktop window (Ticket 13), and,
//! inside an Account (batch 6, Ticket 03; ADR 0020), the Account's
//! Snapshots in their place: a signed-in Mac takes no local Backup, and the
//! ones taken before stay on it, never pruned.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;
use tasknotes_client::session::ChangeKind;
use tasknotes_core::backup::{Backup, BackupKind, RestoreOutcome};
use tasknotes_core::calendar::TimeZone;
use tasknotes_core::export::{ExportFormat, ExportRequest, ExportSummary, suggested_name};
use tasknotes_core::snapshot::{SnapshotEntry, SnapshotKind};
use tauri::{AppHandle, Manager, State};

use crate::account::Desk;

/// How often the app checks this Mac's time zone.
const ZONE_CHECK: Duration = Duration::from_secs(60 * 60);

/// Keeps the Account's time zone this Mac's own (the person travelled), and
/// tells it once per launch when the Directory does not know it yet: the
/// Account's calendar days (Daily Snapshots) follow it. A change refused
/// Offline is tried again an hour later.
pub fn follow_time_zone(app: AppHandle) {
    std::thread::Builder::new()
        .name("tasknotes-time-zone".into())
        .spawn(move || {
            let mut told = false;
            loop {
                let desk = app.state::<Desk>();
                if let (Ok(signed), Some(name)) = (desk.signed(), TimeZone::system_name()) {
                    let unknown = !told && signed.saved.account.time_zone.is_none();
                    match signed.session.store().account_settings() {
                        Ok(settings) if settings.time_zone != name || unknown => {
                            let sent = signed.session.change(
                                ChangeKind::Edit,
                                "set_time_zone",
                                json!({"timeZone": name, "expectedRevision": settings.revision}),
                            );
                            match sent {
                                Ok(_) => told = true,
                                Err(error) => eprintln!(
                                    "Tasknotes could not keep this Mac's time zone: {error}"
                                ),
                            }
                        }
                        _ => {}
                    }
                }
                std::thread::sleep(if told {
                    ZONE_CHECK
                } else {
                    Duration::from_secs(30)
                });
            }
        })
        .expect("Unable to start the time-zone thread");
}

/// A Snapshot as the window shows a Backup.
fn as_backup(entry: SnapshotEntry) -> Backup {
    Backup {
        id: entry.id,
        kind: match entry.kind {
            SnapshotKind::Daily => BackupKind::Daily,
            SnapshotKind::Manual => BackupKind::Manual,
            SnapshotKind::PreRestore => BackupKind::PreRestore,
        },
        created_at: entry.taken_at,
        schema_version: 0,
        size_bytes: 0,
        sha256: String::new(),
    }
}

/// The Account's Snapshots, newest first.
#[tauri::command(async)]
pub fn list_backups(desk: State<'_, Desk>) -> Result<Vec<Backup>, String> {
    let mut entries = desk
        .signed()?
        .online
        .snapshots()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.taken_at));
    Ok(entries.into_iter().map(as_backup).collect())
}

/// A Manual Snapshot of the Account.
#[tauri::command(async)]
pub fn create_backup(desk: State<'_, Desk>) -> Result<Backup, String> {
    let entry = desk
        .signed()?
        .online
        .take_snapshot()
        .map_err(|e| e.to_string())?;
    Ok(as_backup(entry))
}

/// Restores a Snapshot over the Account; every copy, this one too, builds
/// itself again, and the window reloads afterwards.
#[tauri::command(async)]
pub fn restore_backup(desk: State<'_, Desk>, id: String) -> Result<RestoreOutcome, String> {
    let online = &desk.signed()?.online;
    let restored = online
        .snapshots()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or("No such Snapshot")?;
    online.restore(&id).map_err(|e| e.to_string())?;
    let pre_restore = online
        .snapshots()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|entry| entry.kind == SnapshotKind::PreRestore)
        .max_by_key(|entry| entry.taken_at)
        .ok_or("The Pre-restore Snapshot was not found")?;
    Ok(RestoreOutcome {
        restored: as_backup(restored),
        pre_restore: as_backup(pre_restore),
    })
}

/// A restore of the Account rebuilds the copy by itself: nothing to adopt.
#[tauri::command]
pub fn adopt_restored_data() -> Result<(), String> {
    Ok(())
}

/// A human export into Downloads under a new dated name; the person chooses
/// whether Notes marked Exclude from AI are included. The JSON export is
/// the Account's, images included; the Markdown one is written from this
/// Mac's copy. Off the main thread: the first write to Downloads waits for
/// the macOS permission dialog, and the window must not freeze meanwhile.
#[tauri::command(async)]
pub fn export_data(
    app: AppHandle,
    desk: State<'_, Desk>,
    format: ExportFormat,
    include_private_notes: bool,
) -> Result<ExportSummary, String> {
    let folder = app
        .path()
        .download_dir()
        .map_err(|_| "Tasknotes could not find your Downloads folder".to_owned())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default();
    let destination = unused_path(folder, &suggested_name(format, now, TimeZone::system()));
    let signed = desk.signed()?;
    // The summary is the copy's; for JSON the file is the Account's.
    let summary = signed
        .session
        .store()
        .export_data(ExportRequest {
            format,
            destination: destination.clone(),
            include_private_notes,
        })
        .map_err(|error| error.to_string())?;
    if format == ExportFormat::Json {
        let bytes = signed
            .online
            .export_json(include_private_notes)
            .map_err(|e| e.to_string())?;
        std::fs::write(&destination, bytes).map_err(|e| e.to_string())?;
    }
    Ok(summary)
}

/// `name`, or `name (2)` and so on when an earlier export took it.
fn unused_path(folder: PathBuf, name: &str) -> PathBuf {
    let (stem, extension) = match name.strip_suffix(".json") {
        Some(stem) => (stem, ".json"),
        None => (name, ""),
    };
    let mut candidate = folder.join(name);
    let mut n = 2;
    while candidate.symlink_metadata().is_ok() {
        candidate = folder.join(format!("{stem} ({n}){extension}"));
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::unused_path;

    #[test]
    fn a_second_export_in_the_same_minute_gets_its_own_name() {
        let dir = tempfile::tempdir().unwrap();
        let name = "Tasknotes export 2026-10-26 09.26.json";
        assert_eq!(unused_path(dir.path().into(), name), dir.path().join(name));
        std::fs::write(dir.path().join(name), "synthetic").unwrap();
        assert_eq!(
            unused_path(dir.path().into(), name),
            dir.path()
                .join("Tasknotes export 2026-10-26 09.26 (2).json")
        );
    }
}
