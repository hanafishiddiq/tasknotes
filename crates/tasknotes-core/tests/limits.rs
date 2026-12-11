//! Batch 6, Ticket 02 (ADR 0017): a rate limit counts each key's requests
//! in a fixed window and says how long to wait past it.

use tasknotes_core::limits::RateLimit;

const NOW: i64 = 1_790_000_000_000;

#[test]
fn past_the_limit_a_key_waits_until_its_window_is_over() {
    let mut limit = RateLimit::new(3, 60_000);
    for i in 0..3 {
        assert_eq!(limit.hit("account-a", NOW + i), Ok(()));
    }
    // The fourth in the same minute waits out the rest of it.
    assert_eq!(limit.hit("account-a", NOW + 1_000), Err(59));
    assert_eq!(limit.hit("account-a", NOW + 59_500), Err(1));
    // Another key has its own window.
    assert_eq!(limit.hit("account-b", NOW + 1_000), Ok(()));
    // A new window starts once the first is over.
    assert_eq!(limit.hit("account-a", NOW + 60_000), Ok(()));
    assert_eq!(limit.hit("account-a", NOW + 60_001), Ok(()));
    assert_eq!(limit.hit("account-a", NOW + 60_002), Ok(()));
    assert_eq!(limit.hit("account-a", NOW + 60_003), Err(60));
}

#[test]
fn a_refused_request_does_not_count_and_old_windows_are_swept() {
    let mut limit = RateLimit::new(1, 10_000);
    assert_eq!(limit.hit("address", NOW), Ok(()));
    for _ in 0..100 {
        assert!(limit.hit("address", NOW + 1).is_err());
    }
    assert_eq!(limit.hit("address", NOW + 10_000), Ok(()));
    // Many keys, then a sweep once their windows are over: each key still
    // gets its own fresh window.
    for i in 0..10_001 {
        assert_eq!(limit.hit(&format!("k{i}"), NOW), Ok(()));
    }
    assert_eq!(limit.hit("late", NOW + 20_000), Ok(()));
    assert_eq!(limit.hit("k0", NOW + 20_000), Ok(()));
    // A clock that goes back starts a new window rather than wait forever.
    assert_eq!(limit.hit("k1", NOW - 5_000), Ok(()));
}
