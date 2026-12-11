//! Where the device session is kept: the macOS Keychain (ADR 0017), never
//! a file. Tests keep it in memory.

use std::sync::Mutex;

/// A place for one secret: this Mac's device session.
pub trait Secrets: Send + Sync {
    fn get(&self) -> Result<Option<String>, String>;
    fn set(&self, secret: &str) -> Result<(), String>;
    /// Removes it; removing nothing is not an error.
    fn remove(&self) -> Result<(), String>;
}

/// The Keychain item: service `tasknotes`, account `device-session`. The
/// CLI keeps its Agent Key beside it under `agent-key`.
#[cfg(target_os = "macos")]
pub struct Keychain {
    service: String,
    account: String,
}

#[cfg(target_os = "macos")]
impl Keychain {
    pub fn device_session() -> Self {
        Self::named("tasknotes", "device-session")
    }

    /// Another item: tests use their own service, never the app's.
    pub fn named(service: &str, account: &str) -> Self {
        Self {
            service: service.to_owned(),
            account: account.to_owned(),
        }
    }
}

/// `errSecItemNotFound`.
#[cfg(target_os = "macos")]
const NOT_FOUND: i32 = -25300;

#[cfg(target_os = "macos")]
impl Secrets for Keychain {
    fn get(&self) -> Result<Option<String>, String> {
        use security_framework::passwords::get_generic_password;
        match get_generic_password(&self.service, &self.account) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| "The keychain item is not text".to_owned()),
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn set(&self, secret: &str) -> Result<(), String> {
        security_framework::passwords::set_generic_password(
            &self.service,
            &self.account,
            secret.as_bytes(),
        )
        .map_err(|e| e.to_string())
    }

    fn remove(&self) -> Result<(), String> {
        use security_framework::passwords::delete_generic_password;
        match delete_generic_password(&self.service, &self.account) {
            Err(error) if error.code() != NOT_FOUND => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}

/// A secret kept in memory, for tests.
#[derive(Default)]
pub struct InMemory(Mutex<Option<String>>);

impl Secrets for InMemory {
    fn get(&self) -> Result<Option<String>, String> {
        Ok(self.0.lock().map_err(|e| e.to_string())?.clone())
    }

    fn set(&self, secret: &str) -> Result<(), String> {
        *self.0.lock().map_err(|e| e.to_string())? = Some(secret.to_owned());
        Ok(())
    }

    fn remove(&self) -> Result<(), String> {
        *self.0.lock().map_err(|e| e.to_string())? = None;
        Ok(())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Writes a synthetic item to the login keychain under a service of its
    /// own, then removes it: run by hand (`--ignored`), never in CI.
    #[test]
    #[ignore]
    fn the_keychain_keeps_and_forgets_a_secret() {
        let keychain = Keychain::named("tasknotes-test", "device-session");
        keychain.remove().unwrap();
        assert_eq!(keychain.get().unwrap(), None);
        keychain.set("tns_synthetic").unwrap();
        keychain.set("tns_synthetic_2").unwrap();
        assert_eq!(keychain.get().unwrap().as_deref(), Some("tns_synthetic_2"));
        keychain.remove().unwrap();
        keychain.remove().unwrap();
        assert_eq!(keychain.get().unwrap(), None);
    }
}
