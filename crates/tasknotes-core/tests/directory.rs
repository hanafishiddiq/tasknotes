//! Batch 6, Ticket 02 (ADR 0017): the Directory of Accounts. Google
//! sign-in creates an Account, or opens it; the Sign-up Limit sends
//! everyone past it to the Waitlist; sessions are random tokens kept only
//! as hashes, rolling for 30 days. Synthetic people only.

mod support;
use support::*;

use tasknotes_core::directory::{
    DirectoryError, GoogleIdentity, SESSION_DAYS, SessionKind, SignIn,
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
    directory.set_signup_limit(Some(2)).unwrap();
    created(directory.sign_in(&person(2), NOW + 2 * DAY).unwrap());
    assert!(directory.waitlist().unwrap().is_empty());

    // Removing it lets everyone through.
    directory.set_signup_limit(None).unwrap();
    created(directory.sign_in(&person(3), NOW).unwrap());
}

#[test]
fn with_ten_accounts_the_eleventh_person_is_waitlisted() {
    let db = TestDb::new();
    let directory = open_directory(&db).unwrap();
    directory.set_signup_limit(Some(10)).unwrap();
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

    let slow = directory.begin_sign_in(Some(51_234), NOW).unwrap();
    assert_eq!(slow.loopback_port, Some(51_234));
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
