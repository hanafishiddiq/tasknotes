//! Batch 6, Ticket 02 (ADR 0017): the Directory of Accounts. Google
//! sign-in creates an Account, or opens it; the Sign-up Limit sends
//! everyone past it to the Waitlist; sessions are random tokens kept only
//! as hashes, rolling for 30 days. Synthetic people only.

mod support;
use support::*;

use tasknotes_core::directory::{
    DeviceSignIn, DirectoryError, Erased, GoogleIdentity, SESSION_DAYS, SessionKind, SignIn,
};

const DAY: i64 = 24 * 60 * 60 * 1000;
const NOW: i64 = 1_790_000_000_000;

fn person(n: u32) -> GoogleIdentity {
    GoogleIdentity {
        subject: format!("1000000000000000000{n:02}"),
        email: format!("person{n}@example.test"),
        email_verified: true,
        name: Some(format!("Synthetic Person {n}")),
    }
}

fn created(sign_in: SignIn) -> tasknotes_core::directory::AccountInfo {
    match sign_in {
        SignIn::Created(account) => account,
        other => panic!("expected a new Account, got {other:?}"),
    }
}

#[test]
fn a_first_google_sign_in_creates_an_account_and_the_next_opens_it() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let account = created(directory.sign_in(&person(1), NOW).unwrap());
    assert_eq!(account.email, "person1@example.test");
    assert_eq!(account.display_name, "Synthetic Person 1");
    assert_eq!(account.created_at, NOW);
    assert_eq!(account.quota_bytes, 1024 * 1024 * 1024);

    // The same Google account, later, with a changed address: the same
    // Account, found by Google's subject id, not by the address.
    let mut again = person(1);
    again.email = "renamed1@example.test".into();
    match directory.sign_in(&again, NOW + DAY).unwrap() {
        SignIn::Opened(opened) => {
            assert_eq!(opened.id, account.id);
            assert_eq!(opened.email, "renamed1@example.test");
            assert_eq!(opened.last_active_at, NOW + DAY);
            assert_eq!(opened.created_at, NOW);
        }
        other => panic!("expected the same Account, got {other:?}"),
    }
}

#[test]
fn a_google_account_without_a_verified_address_is_refused() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let mut unverified = person(1);
    unverified.email_verified = false;
    assert!(matches!(
        directory.sign_in(&unverified, NOW),
        Err(DirectoryError::EmailNotVerified)
    ));
    assert!(directory.accounts().unwrap().is_empty());
}

#[test]
fn the_sign_up_limit_starts_at_one_and_sends_everyone_past_it_to_the_waitlist_once() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    // Until a client can use an Account, only the Operator signs up.
    assert_eq!(directory.signup_limit().unwrap(), Some(1));
    let operator = created(directory.sign_in(&person(1), NOW).unwrap());

    assert_eq!(
        directory.sign_in(&person(2), NOW).unwrap(),
        SignIn::Waitlisted { limit: 1 }
    );
    assert_eq!(
        directory.sign_in(&person(2), NOW + DAY).unwrap(),
        SignIn::Waitlisted { limit: 1 }
    );
    let waitlist = directory.waitlist().unwrap();
    assert_eq!(waitlist.len(), 1, "{waitlist:?}");
    assert_eq!(waitlist[0].email, "person2@example.test");
    assert_eq!(waitlist[0].added_at, NOW);
    assert_eq!(directory.accounts().unwrap().len(), 1);

    // An Account that exists always opens, the limit only counts new ones.
    assert!(matches!(
        directory.sign_in(&person(1), NOW).unwrap(),
        SignIn::Opened(account) if account.id == operator.id
    ));

    // Raising the limit lets the next sign-in through, off the Waitlist.
    directory.set_signup_limit(Some(2), NOW).unwrap();
    created(directory.sign_in(&person(2), NOW + 2 * DAY).unwrap());
    assert!(directory.waitlist().unwrap().is_empty());

    // Removing it lets everyone through.
    directory.set_signup_limit(None, NOW).unwrap();
    created(directory.sign_in(&person(3), NOW).unwrap());
}

#[test]
fn with_ten_accounts_the_eleventh_person_is_waitlisted() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    directory.set_signup_limit(Some(10), NOW).unwrap();
    for n in 1..=10 {
        created(directory.sign_in(&person(n), NOW).unwrap());
    }
    let eleventh = directory.sign_in(&person(11), NOW).unwrap();
    assert_eq!(eleventh, SignIn::Waitlisted { limit: 10 });
    assert_eq!(
        eleventh.refusal().unwrap(),
        "Tasknotes is limited to 10 people for now"
    );
    assert_eq!(directory.accounts().unwrap().len(), 10);
}

#[test]
fn a_session_is_a_random_token_kept_only_as_a_hash_and_rolls_for_thirty_days() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let account = created(directory.sign_in(&person(1), NOW).unwrap());
    let token = directory
        .start_session(&account.id, SessionKind::Web, NOW)
        .unwrap();
    assert!(token.starts_with("tns_"), "{token}");
    assert_eq!(token.len(), 4 + 64);
    let other = directory
        .start_session(&account.id, SessionKind::Web, NOW)
        .unwrap();
    assert_ne!(token, other);

    // Only its hash is kept.
    let stored: Vec<String> = {
        let conn = sql(&db).unwrap();
        let mut stmt = conn.prepare("SELECT token_hash FROM sessions").unwrap();
        stmt.query_map(params![], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(stored.len(), 2);
    assert!(stored.iter().all(|hash| !hash.contains(&token[4..])));

    let session = directory.session(&token, NOW).unwrap().unwrap();
    assert_eq!(session.account_id, account.id);
    assert_eq!(session.kind, SessionKind::Web);
    assert!(directory.session("tns_unknown", NOW).unwrap().is_none());

    // Used within 30 days, it keeps going for another 30.
    let later = NOW + (SESSION_DAYS - 1) * DAY;
    assert!(directory.session(&token, later).unwrap().is_some());
    assert!(
        directory
            .session(&token, later + (SESSION_DAYS - 1) * DAY)
            .unwrap()
            .is_some()
    );
    // Unused for longer, it is over.
    assert!(
        directory
            .session(&other, NOW + SESSION_DAYS * DAY + 1)
            .unwrap()
            .is_none()
    );

    directory.end_session(&token).unwrap();
    assert!(directory.session(&token, later).unwrap().is_none());
}

#[test]
fn a_sign_in_in_progress_is_used_once_and_only_for_ten_minutes() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let started = directory.begin_sign_in(None, NOW).unwrap();
    assert_eq!(started.verifier.len(), 64);
    assert_ne!(started.state, started.nonce);

    let taken = directory.take_sign_in(&started.state, NOW + 1000).unwrap();
    assert_eq!(taken, started);
    assert!(matches!(
        directory.take_sign_in(&started.state, NOW + 2000),
        Err(DirectoryError::SignInExpired)
    ));

    let slow = directory
        .begin_sign_in(Some(device(51_234, "app")), NOW)
        .unwrap();
    assert_eq!(slow.device, Some(device(51_234, "app")));
    assert!(matches!(
        directory.take_sign_in(&slow.state, NOW + 10 * 60 * 1000 + 1),
        Err(DirectoryError::SignInExpired)
    ));
}

#[test]
fn the_display_name_starts_from_google_and_can_be_changed() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let mut nameless = person(1);
    nameless.name = None;
    let account = created(directory.sign_in(&nameless, NOW).unwrap());
    assert_eq!(account.display_name, "person1");

    let renamed = directory
        .set_display_name(&account.id, "  Synthetic Renamed  ")
        .unwrap();
    assert_eq!(renamed.display_name, "Synthetic Renamed");
    for bad in ["", "   ", &"x".repeat(61), "tab\there"] {
        assert!(
            matches!(
                directory.set_display_name(&account.id, bad),
                Err(DirectoryError::InvalidDisplayName)
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        directory.set_display_name("no-such-account", "Name"),
        Err(DirectoryError::NoSuchAccount)
    ));
}

#[test]
fn the_directory_learns_each_accounts_time_zone() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let account = created(directory.sign_in(&person(1), NOW).unwrap());
    // Unknown until a device says.
    assert_eq!(account.time_zone, None);
    let known = directory
        .set_time_zone(&account.id, "Asia/Jakarta")
        .unwrap();
    assert_eq!(known.time_zone.as_deref(), Some("Asia/Jakarta"));
    assert_eq!(
        directory.account(&account.id).unwrap().time_zone.as_deref(),
        Some("Asia/Jakarta")
    );
    assert!(matches!(
        directory.set_time_zone(&account.id, "Mars/Olympus"),
        Err(DirectoryError::InvalidTimeZone)
    ));
    assert!(matches!(
        directory.set_time_zone("no-such-account", "UTC"),
        Err(DirectoryError::NoSuchAccount)
    ));
}

fn sha256_hex(text: &str) -> String {
    tasknotes_core::task_images::sha256_hex(text.as_bytes())
}

/// A desktop app's sign-in: its loopback port and the SHA-256 of a secret
/// only it knows.
fn device(port: u16, verifier: &str) -> DeviceSignIn {
    DeviceSignIn {
        port,
        challenge: sha256_hex(verifier),
    }
}

#[test]
fn a_desktop_sign_in_names_a_loopback_port_and_the_apps_own_challenge() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    for bad in [
        DeviceSignIn {
            port: 80,
            challenge: sha256_hex("app"),
        },
        DeviceSignIn {
            port: 51_234,
            challenge: "not-a-digest".into(),
        },
    ] {
        assert!(
            matches!(
                directory.begin_sign_in(Some(bad.clone()), NOW),
                Err(DirectoryError::InvalidDeviceSignIn)
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn a_desktop_code_becomes_a_device_session_once_within_a_minute_for_the_app_that_asked() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let account = created(directory.sign_in(&person(1), NOW).unwrap());
    let challenge = sha256_hex("the app's own secret");

    let code = directory
        .issue_device_code(&account.id, &challenge, NOW)
        .unwrap();
    assert!(code.starts_with("tnc_"), "{code}");
    // Another program that caught the code cannot use it without the
    // app's secret, and trying does not spend it.
    assert!(matches!(
        directory.redeem_device_code(&code, "a guess", NOW + 1000),
        Err(DirectoryError::SignInExpired)
    ));
    let (token, signed_in) = directory
        .redeem_device_code(&code, "the app's own secret", NOW + 2000)
        .unwrap();
    assert_eq!(signed_in.id, account.id);
    let session = directory.session(&token, NOW + 3000).unwrap().unwrap();
    assert_eq!(session.kind, SessionKind::Device);
    // Used once.
    assert!(matches!(
        directory.redeem_device_code(&code, "the app's own secret", NOW + 4000),
        Err(DirectoryError::SignInExpired)
    ));
    // And only for a minute.
    let late = directory
        .issue_device_code(&account.id, &challenge, NOW)
        .unwrap();
    assert!(matches!(
        directory.redeem_device_code(&late, "the app's own secret", NOW + 60_001),
        Err(DirectoryError::SignInExpired)
    ));
}

#[test]
fn an_agent_key_is_shown_once_kept_as_a_hash_listed_with_its_last_use_and_revoked_at_once() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    directory.set_signup_limit(None, NOW).unwrap();
    let account = created(directory.sign_in(&person(1), NOW).unwrap());
    let other = created(directory.sign_in(&person(2), NOW).unwrap());

    let (key, secret) = directory
        .create_agent_key(&account.id, "  Claude on the phone  ", NOW)
        .unwrap();
    assert_eq!(key.name, "Claude on the phone");
    assert!(
        secret.starts_with("tnk_") && secret.len() == 4 + 64,
        "{secret}"
    );
    assert_eq!(key.last_used_at, None);
    let stored: Vec<String> = {
        let conn = sql(&db).unwrap();
        let mut stmt = conn.prepare("SELECT key_hash FROM agent_keys").unwrap();
        stmt.query_map(params![], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(stored.iter().all(|hash| !hash.contains(&secret[4..])));

    // A name is unique among an Account's keys, and readable.
    for bad in ["", "Claude on the phone", &"k".repeat(61)] {
        assert!(
            matches!(
                directory.create_agent_key(&account.id, bad, NOW),
                Err(DirectoryError::InvalidKeyName)
            ),
            "{bad:?}"
        );
    }
    // Another Account may use the same name.
    directory
        .create_agent_key(&other.id, "Claude on the phone", NOW)
        .unwrap();

    let used = directory.agent_key(&secret, NOW + DAY).unwrap().unwrap();
    assert_eq!(used.account_id, account.id);
    assert_eq!(used.name, "Claude on the phone");
    assert!(directory.agent_key("tnk_unknown", NOW).unwrap().is_none());
    let listed = directory.agent_keys(&account.id).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].last_used_at, Some(NOW + DAY));

    // Only its own Account revokes it, and then it is refused at once.
    assert!(matches!(
        directory.revoke_agent_key(&other.id, &key.id, NOW),
        Err(DirectoryError::NoSuchKey)
    ));
    directory
        .revoke_agent_key(&account.id, &key.id, NOW + DAY)
        .unwrap();
    assert!(
        directory
            .agent_key(&secret, NOW + DAY + 1)
            .unwrap()
            .is_none()
    );
    assert!(directory.agent_keys(&account.id).unwrap().is_empty());
    // Its name is free again.
    directory
        .create_agent_key(&account.id, "Claude on the phone", NOW + DAY)
        .unwrap();
}

#[test]
fn the_operator_sets_the_limit_and_a_quota_and_each_change_is_logged_without_an_address() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    let account = created(directory.sign_in(&person(1), NOW).unwrap());
    directory.set_signup_limit(Some(10), NOW + 1).unwrap();
    assert_eq!(directory.signup_limit().unwrap(), Some(10));

    let changed = directory
        .set_quota(&account.id, 5_000_000, NOW + 2)
        .unwrap();
    assert_eq!(changed.quota_bytes, 5_000_000);
    for bad in [-1, 1024_i64.pow(4) + 1] {
        assert!(
            matches!(
                directory.set_quota(&account.id, bad, NOW),
                Err(DirectoryError::InvalidQuota)
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        directory.set_quota("no-such-account", 1, NOW),
        Err(DirectoryError::NoSuchAccount)
    ));
    // Every request then carries the quota, so a write is checked against
    // it without asking the Directory again.
    let token = directory
        .start_session(&account.id, SessionKind::Web, NOW)
        .unwrap();
    let session = directory.session(&token, NOW).unwrap().unwrap();
    assert_eq!(session.quota_bytes, 5_000_000);
    let (_, secret) = directory
        .create_agent_key(&account.id, "Synthetic agent", NOW)
        .unwrap();
    let key = directory.agent_key(&secret, NOW).unwrap().unwrap();
    assert_eq!(key.quota_bytes, 5_000_000);

    let log = directory.operator_log(10).unwrap();
    let actions: Vec<&str> = log.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, ["quota_set", "signup_limit_set"]);
    assert_eq!(log[0].account_id.as_deref(), Some(account.id.as_str()));
    assert_eq!(
        log[0].detail,
        serde_json::json!({"from": 1024 * 1024 * 1024, "to": 5_000_000})
    );
    assert_eq!(log[1].detail, serde_json::json!({"from": 1, "to": 10}));
    assert!(!format!("{log:?}").contains("example.test"));
}

#[test]
fn deleting_an_account_needs_its_email_cuts_every_door_at_once_and_logs_only_counts() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    directory.set_signup_limit(None, NOW).unwrap();
    let account = created(directory.sign_in(&person(1), NOW).unwrap());
    let other = created(directory.sign_in(&person(2), NOW).unwrap());
    let web = directory
        .start_session(&account.id, SessionKind::Web, NOW)
        .unwrap();
    directory
        .start_session(&account.id, SessionKind::Device, NOW)
        .unwrap();
    let (_, secret) = directory
        .create_agent_key(&account.id, "Synthetic agent", NOW)
        .unwrap();
    let kept = directory
        .start_session(&other.id, SessionKind::Web, NOW)
        .unwrap();

    let preview = directory.deletion_preview(&account.id).unwrap();
    assert_eq!(preview.account.email, "person1@example.test");
    assert_eq!((preview.sessions, preview.agent_keys), (2, 1));

    // The email must be typed exactly; nothing changes otherwise.
    for typed in ["", "person2@example.test", "person1@example"] {
        assert!(
            matches!(
                directory.begin_account_deletion(&account.id, typed, NOW),
                Err(DirectoryError::ConfirmationMismatch)
            ),
            "{typed:?}"
        );
    }
    assert!(directory.session(&web, NOW).unwrap().is_some());
    // Finishing first is refused: the data must be erased in between.
    assert!(matches!(
        directory.finish_account_deletion(&account.id, &Erased::default(), NOW),
        Err(DirectoryError::DeletionNotStarted)
    ));

    let deleting = directory
        .begin_account_deletion(&account.id, "  Person1@Example.test ", NOW + 1)
        .unwrap();
    assert_eq!(deleting.deleting_at, Some(NOW + 1));
    // No session, key or sign-in reaches it any more.
    assert!(directory.session(&web, NOW + 2).unwrap().is_none());
    assert!(directory.agent_key(&secret, NOW + 2).unwrap().is_none());
    assert!(matches!(
        directory.sign_in(&person(1), NOW + 2),
        Err(DirectoryError::AccountDeleting)
    ));
    // Started again (an erase that failed half way), it changes nothing.
    let again = directory
        .begin_account_deletion(&account.id, "person1@example.test", NOW + 3)
        .unwrap();
    assert_eq!(again.deleting_at, Some(NOW + 1));
    // Another Account keeps going.
    assert!(directory.session(&kept, NOW + 2).unwrap().is_some());

    let erased = Erased {
        database_bytes: 4096,
        images: 2,
        image_bytes: 3000,
        snapshots: 1,
    };
    directory
        .finish_account_deletion(&account.id, &erased, NOW + 4)
        .unwrap();
    assert!(matches!(
        directory.account(&account.id),
        Err(DirectoryError::NoSuchAccount)
    ));
    assert_eq!(directory.accounts().unwrap().len(), 1);

    let log = directory.operator_log(10).unwrap();
    let actions: Vec<&str> = log.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "account_deleted",
            "account_deletion_started",
            "signup_limit_set"
        ]
    );
    assert_eq!(
        log[0].detail,
        serde_json::json!({"database_bytes": 4096, "images": 2, "image_bytes": 3000, "snapshots": 1})
    );
    assert_eq!(
        log[1].detail,
        serde_json::json!({"sessions": 2, "agent_keys": 1})
    );
    assert!(!format!("{log:?}").contains("example.test"));

    // The same Google account may sign up again: a new, empty Account.
    let fresh = created(directory.sign_in(&person(1), NOW + 5).unwrap());
    assert_ne!(fresh.id, account.id);
}
