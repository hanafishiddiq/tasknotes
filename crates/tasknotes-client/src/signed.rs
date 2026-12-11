//! What this Mac keeps of its Account (ADR 0016, 0017): which Account it is
//! signed in to (`account.json`, no secret), the device session in the
//! keychain, and one Device Copy per Account under `accounts/<id>/`. The
//! data from before Accounts (`tasknotes.db`) is never among them.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tasknotes_core::directory::AccountInfo;

use crate::keychain::Secrets;

/// The Account this Mac is signed in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// Where Tasknotes online is, such as `https://tasknotes.example`.
    pub origin: String,
    pub account: AccountInfo,
}

/// The app data folder.
#[derive(Debug, Clone)]
pub struct Place {
    root: PathBuf,
}

impl Place {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }

    fn account_file(&self) -> PathBuf {
        self.root.join("account.json")
    }

    /// The folder of one Account's Device Copy.
    pub fn account_dir(&self, account_id: &str) -> PathBuf {
        // Account ids are the Directory's (`acct_` and hex); anything else
        // would never name a folder outside `accounts/`.
        let safe: String = account_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        self.root.join("accounts").join(safe)
    }

    /// One Account's Device Copy.
    pub fn copy_path(&self, account_id: &str) -> PathBuf {
        self.account_dir(account_id).join("copy.db")
    }

    /// Whether this Account's copy holds changes not yet sent.
    pub fn holds_pending(&self, account_id: &str) -> bool {
        let path = self.copy_path(account_id);
        path.is_file()
            && tasknotes_core::device_copy::DeviceCopy::open(&path, account_id)
                .and_then(|copy| copy.pending())
                .is_ok_and(|pending| !pending.is_empty())
    }

    /// The database from before Accounts, which is only ever read.
    pub fn before_accounts(&self) -> PathBuf {
        self.root.join("tasknotes.db")
    }

    /// The Account this Mac is signed in to, if its session is still in the
    /// keychain.
    pub fn signed_in(&self, secrets: &dyn Secrets) -> Option<(Saved, String)> {
        let text = std::fs::read(self.account_file()).ok()?;
        let saved: Saved = serde_json::from_slice(&text).ok()?;
        let token = secrets.get().ok()??;
        Some((saved, token))
    }

    /// Keeps a new sign-in: the session in the keychain, the rest here.
    pub fn sign_in(&self, saved: &Saved, token: &str, secrets: &dyn Secrets) -> Result<(), String> {
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        secrets.set(token)?;
        let text = serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())?;
        let file = self.account_file();
        let partial = file.with_extension("json.partial");
        std::fs::write(&partial, text).map_err(|e| e.to_string())?;
        std::fs::rename(&partial, &file).map_err(|e| e.to_string())
    }

    /// Keeps the Account's details after a change (its display name).
    pub fn update(&self, saved: &Saved) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())?;
        std::fs::write(self.account_file(), text).map_err(|e| e.to_string())
    }

    /// Forgets the sign-in: the session, the record and the Account's
    /// Device Copy, unless the copy still holds Pending Changes: those stay
    /// and are sent once this Mac signs in to the same Account again
    /// (ADR 0021). The data from before Accounts and its Backups stay.
    pub fn sign_out(&self, secrets: &dyn Secrets) -> Result<(), String> {
        let saved = std::fs::read(self.account_file())
            .ok()
            .and_then(|text| serde_json::from_slice::<Saved>(&text).ok());
        secrets.remove()?;
        if let Some(saved) = saved {
            let dir = self.account_dir(&saved.account.id);
            if dir.exists() && !self.holds_pending(&saved.account.id) {
                std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
            }
        }
        match std::fs::remove_file(self.account_file()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}
