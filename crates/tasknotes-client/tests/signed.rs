//! Batch 6, Ticket 03: what the Mac keeps of its Account, and signing out.
//! The keychain is in memory here (the real one is tested by hand).

use tasknotes_client::keychain::{InMemory, Secrets};
use tasknotes_client::signed::{Place, Saved};
use tasknotes_core::device_copy::DeviceCopy;
use tasknotes_core::directory::AccountInfo;

fn saved(id: &str) -> Saved {
    Saved {
        origin: "http://127.0.0.1:8787".into(),
        account: AccountInfo {
            id: id.into(),
            email: "river@example.com".into(),
            display_name: "River".into(),
            time_zone: None,
            created_at: 1,
            last_active_at: 1,
            quota_bytes: 1_000_000,
            deleting_at: None,
        },
    }
}

#[test]
fn signing_out_forgets_the_session_and_the_copy_but_never_the_old_data() {
    let root = tempfile::tempdir().unwrap();
    let place = Place::new(root.path());
    let secrets = InMemory::default();
    assert!(place.signed_in(&secrets).is_none());

    // The data from before Accounts, which signing out leaves alone.
    std::fs::write(place.before_accounts(), b"old").unwrap();
    place
        .sign_in(&saved("acct_1"), "tns_synthetic", &secrets)
        .unwrap();
    let (back, token) = place.signed_in(&secrets).unwrap();
    assert_eq!(back, saved("acct_1"));
    assert_eq!(token, "tns_synthetic");
    // No secret in the file.
    let text = std::fs::read_to_string(root.path().join("account.json")).unwrap();
    assert!(!text.contains("tns_"));

    let copy = DeviceCopy::open(&place.copy_path("acct_1"), "acct_1").unwrap();
    drop(copy);
    assert!(place.copy_path("acct_1").exists());

    place.sign_out(&secrets).unwrap();
    assert!(place.signed_in(&secrets).is_none());
    assert_eq!(secrets.get().unwrap(), None);
    assert!(!place.account_dir("acct_1").exists());
    assert_eq!(std::fs::read(place.before_accounts()).unwrap(), b"old");
    // Signing out twice is not an error.
    place.sign_out(&secrets).unwrap();
}

#[test]
fn signing_out_keeps_a_copy_that_holds_unsent_changes() {
    let root = tempfile::tempdir().unwrap();
    let place = Place::new(root.path());
    let secrets = InMemory::default();
    place
        .sign_in(&saved("acct_1"), "tns_synthetic", &secrets)
        .unwrap();
    let copy = DeviceCopy::open(&place.copy_path("acct_1"), "acct_1").unwrap();
    copy.begin_rebuild(false).unwrap();
    copy.finish_rebuild(0).unwrap();
    copy.apply_local(
        "create_task",
        serde_json::json!({"title": "Typed offline", "description": ""}),
    )
    .unwrap();
    drop(copy);
    place.sign_out(&secrets).unwrap();
    assert!(place.signed_in(&secrets).is_none());
    // Signed in again to the same Account, the change is still there to send.
    place
        .sign_in(&saved("acct_1"), "tns_synthetic", &secrets)
        .unwrap();
    let copy = DeviceCopy::open(&place.copy_path("acct_1"), "acct_1").unwrap();
    assert_eq!(copy.pending().unwrap().len(), 1);
}

#[test]
fn a_session_missing_from_the_keychain_is_signed_out() {
    let root = tempfile::tempdir().unwrap();
    let place = Place::new(root.path());
    let secrets = InMemory::default();
    place
        .sign_in(&saved("acct_2"), "tns_synthetic", &secrets)
        .unwrap();
    secrets.remove().unwrap();
    assert!(place.signed_in(&secrets).is_none());
}

#[test]
fn an_account_id_never_names_a_folder_outside_accounts() {
    let root = tempfile::tempdir().unwrap();
    let place = Place::new(root.path());
    assert_eq!(
        place.account_dir("../../etc"),
        root.path().join("accounts").join("etc")
    );
}
