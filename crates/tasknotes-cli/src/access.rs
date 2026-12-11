//! What the process was started with. The CLI reaches the person's Account
//! with an Agent Key; the local data directory and its access file it once
//! used are retired (batch 6, Ticket 03).

use std::ffi::OsString;

/// What the process was started with, so tests never depend on the real
/// environment.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// `TASKNOTES_DATA_DIR`: only to say it is retired.
    pub data_dir: Option<OsString>,
    /// `TASKNOTES_AGENT_KEY`: the Agent Key that reaches the Account.
    pub agent_key: Option<OsString>,
    /// `TASKNOTES_URL`: the Account's address.
    pub url: Option<OsString>,
    /// Whether to look for an Agent Key in the system keychain too (the
    /// real programs do; tests never touch the keychain).
    pub keychain: bool,
}
