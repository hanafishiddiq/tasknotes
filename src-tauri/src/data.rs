//! Snapshots, restore and export for the desktop window. Inside an
//! Account (batch 6, Tickets 03 and 08; ADR 0020) the Backups in Settings
//! are the Account's Snapshots: a signed-in Mac takes no local Backup, and
//! the ones taken before stay on it, never pruned.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;
use tasknotes_client::session::ChangeKind;
use tasknotes_core::calendar::TimeZone;
use tasknotes_core::export::{ExportFormat, ExportRequest, ExportSummary, suggested_name};
use tasknotes_core::snapshot::SnapshotEntry;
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

/// What a restore answers the window: the Snapshot restored and the
/// Pre-restore one kept before it.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    restored: SnapshotEntry,
    pre_restore: SnapshotEntry,
}

/// The Account's Snapshots (Daily, Manual and Pre-restore), newest first,
/// each with its size (batch 6, Ticket 08).
#[tauri::command(async)]
pub fn list_snapshots(desk: State<'_, Desk>) -> Result<Vec<SnapshotEntry>, String> {
    let mut entries = desk
        .signed()?
        .online
        .snapshots()
        .map_err(|e| e.to_string())?;
    newest_first(&mut entries);
    Ok(entries)
}

fn newest_first(entries: &mut [SnapshotEntry]) {
    entries.sort_by(|a, b| (b.taken_at, &b.id).cmp(&(a.taken_at, &a.id)));
}

/// A Manual Snapshot of the Account; the Worker keeps the 10 newest.
#[tauri::command(async)]
pub fn take_snapshot(desk: State<'_, Desk>) -> Result<SnapshotEntry, String> {
    desk.signed()?
        .online
        .take_snapshot()
        .map_err(|e| e.to_string())
}

/// Restores a Snapshot over the Account after a Pre-restore one is kept.
/// Every Device Copy, this Mac's too, rebuilds through its resync; the
/// window reads everything again once this one has.
#[tauri::command(async)]
pub fn restore_snapshot(desk: State<'_, Desk>, id: String) -> Result<Restored, String> {
    let online = &desk.signed()?.online;
    let restored = online
        .snapshots()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or("No such Snapshot")?;
    let pre_restore = online.restore(&id).map_err(|e| e.to_string())?;
    Ok(Restored {
        restored,
        pre_restore,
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
    use super::{newest_first, unused_path};
    use tasknotes_core::snapshot::{SnapshotEntry, SnapshotKind};

    #[test]
    fn snapshots_are_listed_newest_first() {
        let daily = SnapshotEntry::new(SnapshotKind::Daily, 1_000);
        let manual = SnapshotEntry::new(SnapshotKind::Manual, 3_000);
        let pre = SnapshotEntry::new(SnapshotKind::PreRestore, 2_000);
        let mut entries = vec![daily.clone(), manual.clone(), pre.clone()];
        newest_first(&mut entries);
        assert_eq!(entries, vec![manual, pre, daily]);
    }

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
