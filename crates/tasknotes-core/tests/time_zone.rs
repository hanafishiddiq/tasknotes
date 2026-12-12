//! Batch 6, Ticket 01 (ADR 0015): each database keeps the Account's IANA
//! time zone, and the core reads calendar days from it on every host: a
//! server has no local zone, and Windows had none in the core (it fell back
//! to UTC). Overdue marks stay in the window. Synthetic data only.

mod support;
use support::*;

use serde_json::json;
use tasknotes_core::account_settings::SetTimeZone;
use tasknotes_core::calendar::TimeZone;
use tasknotes_core::commands::{Envelope, FeedRead};
use tasknotes_core::pomodoro::{EndedSession, HistoryRange, SessionOutcome};
use tasknotes_core::tasks::{TaskError, TaskStore};

const HOUR: i64 = 3_600_000;
/// 2026-01-15 12:00 UTC: winter in New York (UTC-5).
const JAN_15_NOON_UTC: i64 = 1_768_478_400_000;
/// 2026-07-15 12:00 UTC: summer in New York (UTC-4).
const JUL_15_NOON_UTC: i64 = 1_784_116_800_000;
/// 2026-11-09 20:00 UTC: already 2026-11-10 in Jakarta (UTC+7).
const NOV_9_8PM_UTC: i64 = 1_794_254_400_000;

fn set(store: &TaskStore, zone: &str) -> Result<i64, TaskError> {
    let revision = store.account_settings()?.revision;
    store
        .set_time_zone(SetTimeZone {
            time_zone: zone.into(),
            expected_revision: revision,
        })
        .map(|settings| settings.revision)
}

#[test]
fn a_new_database_keeps_a_named_time_zone() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let settings = store.account_settings().unwrap();
    assert_eq!(settings.revision, 1);
    let zone = TimeZone::named(&settings.time_zone).expect("a known IANA name");
    assert_eq!(zone.name(), settings.time_zone);
    // Online, a database starts in UTC until the device that signs in
    // gives its own zone (Ticket 02). A file starts in the Mac's own.
    #[cfg(target_arch = "wasm32")]
    assert_eq!(settings.time_zone, "UTC");
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(
        Some(settings.time_zone),
        TimeZone::system_name().or(Some("UTC".into()))
    );
}

#[test]
fn days_and_offsets_follow_the_named_zone_and_its_daylight_saving() {
    let new_york = TimeZone::named("America/New_York").unwrap();
    assert_eq!(new_york.offset_seconds(JAN_15_NOON_UTC), -5 * 3600);
    assert_eq!(new_york.offset_seconds(JUL_15_NOON_UTC), -4 * 3600);
    let jakarta = TimeZone::named("Asia/Jakarta").unwrap();
    assert_eq!(jakarta.offset_seconds(NOV_9_8PM_UTC), 7 * 3600);
    assert_eq!(
        jakarta.day_of(NOV_9_8PM_UTC),
        TimeZone::UTC.day_of(NOV_9_8PM_UTC) + 1
    );
    for unknown in ["", "Mars/Olympus", "asia/jakarta ", "Local", "+07:00"] {
        assert!(TimeZone::named(unknown).is_none(), "{unknown:?}");
    }
}

#[test]
fn the_time_zone_takes_any_known_iana_name_and_checks_the_revision() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    assert_eq!(set(&store, "Asia/Jakarta").unwrap(), 2);
    assert_eq!(store.time_zone().unwrap().name(), "Asia/Jakarta");
    assert!(matches!(
        set(&store, "Mars/Olympus"),
        Err(TaskError::InvalidTimeZone)
    ));
    let stale = store.set_time_zone(SetTimeZone {
        time_zone: "Europe/Paris".into(),
        expected_revision: 1,
    });
    assert!(matches!(stale, Err(TaskError::SettingsRevisionConflict)));
    assert_eq!(store.account_settings().unwrap().time_zone, "Asia/Jakarta");
    // Reopening keeps it.
    assert_eq!(
        open(&db).unwrap().time_zone().unwrap().name(),
        "Asia/Jakarta"
    );
}

// Native only: it reads the computer's own zone, which a Durable Object does not have.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_desktop_follows_the_computers_zone_when_it_differs() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let Some(here) = TimeZone::system_name() else {
        return;
    };
    let elsewhere = if here == "Pacific/Kiritimati" {
        "UTC"
    } else {
        "Pacific/Kiritimati"
    };
    set(&store, elsewhere).unwrap();
    let followed = store.follow_this_computers_time_zone().unwrap().unwrap();
    assert_eq!(followed.time_zone, here);
    assert_eq!(store.follow_this_computers_time_zone().unwrap(), None);
    assert_eq!(TimeZone::system().name(), here);
}

#[test]
fn only_the_persons_own_device_sets_the_time_zone() {
    let db = TestDb::new();
    open(&db).unwrap();
    for interface in [Interface::Cli, Interface::Mcp] {
        let store = open_as(&db, interface).unwrap();
        assert!(matches!(
            set(&store, "Asia/Jakarta"),
            Err(TaskError::DesktopOnly)
        ));
        // Every interface reads it.
        store.time_zone().unwrap();
    }
}

#[test]
fn a_session_kept_without_an_offset_falls_on_the_accounts_day() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    // As schema v22 stored it: no offset of its own.
    sql(&db)
        .unwrap()
        .execute(
            "INSERT INTO pomodoro_sessions
               (id, started_at, planned_seconds, outcome, ended_at, created_at)
             VALUES ('old', ?1, 1500, 'stopped', ?1 + 600000, ?1)",
            params![NOV_9_8PM_UTC],
        )
        .unwrap();
    let everything = HistoryRange {
        from: None,
        to: None,
    };
    let day = |store: &TaskStore| {
        let page = store.pomodoro_history(&everything, 10, None).unwrap();
        (
            page.items[0].date.clone(),
            page.items[0].sessions[0].utc_offset_seconds,
        )
    };
    set(&store, "UTC").unwrap();
    assert_eq!(day(&store), ("2026-11-09".into(), 0));
    set(&store, "Asia/Jakarta").unwrap();
    assert_eq!(day(&store), ("2026-11-10".into(), 7 * 3600));

    // A session with its own offset keeps its own day, whatever the zone.
    store
        .record_pomodoro_session(EndedSession {
            task_id: None,
            started_at: NOV_9_8PM_UTC + HOUR,
            utc_offset_seconds: 0,
            planned_seconds: 1500,
            overtime_seconds: 0,
            outcome: SessionOutcome::Finished,
            stopped_after_seconds: None,
            ended_at: NOV_9_8PM_UTC + HOUR + 1_500_000,
        })
        .unwrap();
    let page = store.pomodoro_history(&everything, 10, None).unwrap();
    let dates: Vec<&str> = page.items.iter().map(|d| d.date.as_str()).collect();
    assert_eq!(dates, ["2026-11-10", "2026-11-09"]);
}

#[test]
fn setting_the_time_zone_is_a_command_and_reaches_every_copy() {
    let db = TestDb::new();
    let store = open(&db).unwrap();
    let outcome = store
        .run_command(Envelope {
            command: "set_time_zone".into(),
            args: json!({"timeZone": "Asia/Jakarta", "expectedRevision": 1}),
            read_revision: 0,
            client_change_id: "tz-1".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(outcome.ok, "{outcome:?}");
    assert_eq!(outcome.result.unwrap()["timeZone"], "Asia/Jakarta");
    let FeedRead::Entries { entries, .. } = store.feed_after(0, 10).unwrap() else {
        panic!("entries");
    };
    let row = entries[0]
        .rows
        .iter()
        .find(|r| r.table == "account_settings")
        .expect("the settings row is fed");
    assert_eq!(row.row.as_ref().unwrap()["time_zone"], "Asia/Jakarta");
}
