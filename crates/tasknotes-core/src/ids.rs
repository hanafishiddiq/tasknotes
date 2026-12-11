//! New ids for the rows a change creates (batch 6, ADR 0016).
//!
//! A Device Copy runs a person's change at once, as a Pending Change, and
//! the Account runs the same command again as the authority. Both must
//! create the same ids, or the next change the device makes would name a
//! Task the Account never had. So inside a command the ids come from its
//! `client_change_id`: the n-th id a command creates is a name-based UUID
//! (version 5) of that id and n, the same on every host. Outside a command
//! they stay random.

use std::cell::RefCell;

use uuid::Uuid;

/// The namespace of ids made from a change's id.
const NAMESPACE: Uuid = Uuid::from_u128(0x6f1d_6a3c_2b0e_4a57_9c1e_5d1f_04b7_a9e2);

thread_local! {
    /// The running command's id and how many ids it has made.
    static SEED: RefCell<Option<(String, u32)>> = const { RefCell::new(None) };
}

/// A new id: random, or the next one of the running command.
pub(crate) fn new_id() -> String {
    SEED.with(|seed| match &mut *seed.borrow_mut() {
        Some((change, made)) => {
            *made += 1;
            Uuid::new_v5(&NAMESPACE, format!("{change}#{made}").as_bytes()).to_string()
        }
        None => Uuid::new_v4().to_string(),
    })
}

/// Runs `f` with the ids of the change `client_change_id`.
pub(crate) fn seeded<T>(client_change_id: &str, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<(String, u32)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            SEED.with(|seed| *seed.borrow_mut() = previous);
        }
    }
    let previous = SEED.with(|seed| seed.replace(Some((client_change_id.to_owned(), 0))));
    let _restore = Restore(previous);
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_makes_the_same_ids_on_every_host() {
        let first = seeded("change-1", || [new_id(), new_id()]);
        let again = seeded("change-1", || [new_id(), new_id()]);
        let other = seeded("change-2", new_id);
        assert_eq!(first, again);
        assert_ne!(first[0], first[1]);
        assert_ne!(first[0], other);
        assert_ne!(new_id(), new_id());
    }
}
