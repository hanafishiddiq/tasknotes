//! The CLI and `tasknotes-mcp` with an Agent Key (batch 6, ADR 0018): thin
//! clients of the person's Account. The key comes from `TASKNOTES_AGENT_KEY`
//! or, without it, from the system keychain (macOS Keychain or the Secret
//! Service, as service `tasknotes`, account `agent-key`); the Account's
//! address from `TASKNOTES_URL`. Every command keeps its words and its JSON
//! envelope: the Account runs it on its own database (`run_in_account`) and
//! sends the outcome back. They keep no copy of the data.
//!
//! The key travels only in the `Authorization` header, over HTTPS (plain
//! HTTP only to this computer's own loopback address, for tests). It is
//! never printed, logged or put in an address.

use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tasknotes_core::directory::AGENT_KEY_PREFIX;
use tasknotes_core::export::write_received_export;
use tasknotes_core::tasks::TaskError;

use crate::access::Environment;
use crate::args::{Spec, parse};
use crate::contract::{self, CliError};
use crate::{Outcome, USAGE, error_outcome, flags};

/// The environment variable that holds an Agent Key.
pub const KEY_VARIABLE: &str = "TASKNOTES_AGENT_KEY";
/// The environment variable that holds the Account's address.
pub const URL_VARIABLE: &str = "TASKNOTES_URL";
/// Where the keychain keeps the key: this service and account name.
pub const KEYCHAIN_SERVICE: &str = "tasknotes";
pub const KEYCHAIN_ACCOUNT: &str = "agent-key";

/// The largest answer read, in bytes (an export holds every image).
const ANSWER_MAX: u64 = 2 * 1024 * 1024 * 1024;

/// Shown by `access grant` and `access revoke` with an Agent Key.
pub const AGENT_KEYS: &str = "Tasknotes is reached through your Account with an Agent Key, \
    so there is nothing to grant here. Make or revoke Agent Keys in the Tasknotes app \
    (Settings, Agent Keys) or on the Tasknotes website; give one to this computer as TASKNOTES_AGENT_KEY or in the keychain \
    (service tasknotes, account agent-key).";

/// Where the key was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Environment,
    Keychain,
}

impl KeySource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::Keychain => "keychain",
        }
    }
}

/// An Account reached with an Agent Key.
pub struct Account {
    origin: String,
    key: String,
    source: KeySource,
    agent: ureq::Agent,
}

/// The key is left out on purpose.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("origin", &self.origin)
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

/// An HTTP answer from the Account.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Account {
    /// The Account this process should use: `None` when there is no Agent
    /// Key, so the local data directory is used as before.
    pub fn find(env: &Environment) -> Result<Option<Self>, CliError> {
        let given = env
            .agent_key
            .as_ref()
            .filter(|key| !key.is_empty())
            .map(|key| {
                key.to_str().map(str::to_owned).ok_or_else(|| {
                    CliError::new(
                        "not_signed_in",
                        format!("{KEY_VARIABLE} is not an Agent Key"),
                    )
                })
            })
            .transpose()?;
        let (key, source) = match given {
            Some(key) => (key, KeySource::Environment),
            None => match env.keychain.then(keychain_key).flatten() {
                Some(key) => (key, KeySource::Keychain),
                None => return Ok(None),
            },
        };
        let key = key.trim().to_owned();
        if !key.starts_with(AGENT_KEY_PREFIX) || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(CliError::new(
                "not_signed_in",
                format!(
                    "The Agent Key from the {} is not one: Agent Keys start with tnk_",
                    source.as_str()
                ),
            ));
        }
        let url = env
            .url
            .as_ref()
            .and_then(|url| url.to_str())
            .filter(|url| !url.is_empty())
            .ok_or_else(|| {
                CliError::new(
                    "not_configured",
                    format!(
                        "Set {URL_VARIABLE} to your Tasknotes address (https://…) \
                         to use the Agent Key"
                    ),
                )
            })?;
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .into();
        Ok(Some(Self {
            origin: origin(url)?,
            key,
            source,
            agent,
        }))
    }

    /// The Account's address, such as `https://tasknotes.example`.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn source(&self) -> KeySource {
        self.source
    }

    /// POST `body` (JSON) to `path` with the key, and read the whole answer.
    pub fn post(
        &self,
        path: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Reply, CliError> {
        let mut request = self
            .agent
            .post(format!("{}{path}", self.origin))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let unreachable = |error: ureq::Error| {
            CliError::new(
                "storage_unavailable",
                format!("Tasknotes at {} could not be reached: {error}", self.origin),
            )
        };
        let mut response = request.send(body).map_err(unreachable)?;
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let body = response
            .body_mut()
            .with_config()
            .limit(ANSWER_MAX)
            .read_to_vec()
            .map_err(unreachable)?;
        Ok(Reply {
            status: response.status().as_u16(),
            content_type,
            body,
        })
    }
}

/// `url` as an origin: `https://host[:port]`, or `http://` to this
/// computer's loopback address only, so the key never travels in the clear.
pub fn origin(url: &str) -> Result<String, CliError> {
    let wrong = || {
        CliError::new(
            "not_configured",
            format!(
                "{URL_VARIABLE} must be an https:// address with no path, such as https://tasknotes.example"
            ),
        )
    };
    let url = url.trim().trim_end_matches('/');
    let (scheme, authority) = url.split_once("://").ok_or_else(wrong)?;
    if authority.is_empty() || authority.contains(['/', '?', '#', '@', ' ']) {
        return Err(wrong());
    }
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    match scheme {
        "https" => {}
        "http" if matches!(host, "127.0.0.1" | "localhost" | "::1") => {}
        _ => return Err(wrong()),
    }
    Ok(format!("{scheme}://{authority}"))
}

/// The key the keychain keeps for Tasknotes, if any. Nothing is shown to
/// the person: a missing entry or tool is simply no key.
fn keychain_key() -> Option<String> {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/bin/security");
        command.args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            KEYCHAIN_ACCOUNT,
            "-w",
        ]);
        command
    } else if cfg!(unix) {
        let mut command = Command::new("secret-tool");
        command.args([
            "lookup",
            "service",
            KEYCHAIN_SERVICE,
            "account",
            KEYCHAIN_ACCOUNT,
        ]);
        command
    } else {
        // Windows Credential Manager comes with the Windows app (Ticket 06).
        return None;
    };
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let key = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!key.is_empty()).then_some(key)
}

/// Run one command on the Account: the same words, the same envelope.
pub fn run(account: &Account, args: &[String]) -> Outcome {
    let result = match args {
        [noun, verb, words @ ..] if noun == "access" => access(account, verb, words),
        [noun, ..] if noun == "backup" => Err(CliError::new(
            "desktop_only",
            "Your Account keeps its own Snapshots, one a day; see and restore them on \
             the Tasknotes website",
        )),
        [noun, verb, words @ ..] if noun == "export" => export(account, verb, words),
        [_, _, ..] => return call(account, &json!({ "args": args })),
        _ => Err(CliError::invalid(USAGE)),
    };
    match result {
        Ok(body) => Outcome { exit_code: 0, body },
        Err(error) => error_outcome(&error),
    }
}

fn access(account: &Account, verb: &str, words: &[String]) -> Result<Value, CliError> {
    let p = parse(
        words,
        &Spec {
            values: &[],
            repeated: &[],
            switches: &["mcp"],
            positionals: 0,
        },
    )?;
    match verb {
        "status" if !p.has("mcp") => Ok(contract::success_item(json!({
            "cli": true,
            "mcp": true,
            "account": account.origin(),
            "agent_key": account.source().as_str(),
        }))),
        "grant" | "revoke" => Err(CliError::new("uses_agent_key", AGENT_KEYS)),
        _ => Err(CliError::invalid(USAGE)),
    }
}

/// `export json|markdown --out PATH`: the Account sends its JSON export
/// (never a Note excluded from AI) and it is written here, as a local
/// export is.
fn export(account: &Account, verb: &str, words: &[String]) -> Result<Value, CliError> {
    let format = crate::data::export_format(verb)?;
    let p = parse(words, &flags(&["out"], 0))?;
    let destination = std::path::PathBuf::from(p.required("out")?);
    if destination.symlink_metadata().is_ok() {
        return Err(TaskError::ExportDestinationExists.into());
    }
    let outcome = call(account, &json!({ "export": true }));
    if outcome.exit_code != 0 {
        return Err(failure_of(&outcome));
    }
    let document = serde_json::to_vec(&outcome.body).map_err(|e| {
        CliError::new(
            "storage_unavailable",
            format!("The export could not be read: {e}"),
        )
    })?;
    let summary = write_received_export(&document, format, &destination)?;
    Ok(contract::success_item(crate::data::export_summary(
        &summary,
    )))
}

/// An outcome's refusal as an error, keeping its code when it is one the
/// contract knows.
fn failure_of(outcome: &Outcome) -> CliError {
    let error = &outcome.body["error"];
    CliError::new(
        known_code(error["code"].as_str().unwrap_or_default()),
        error["message"]
            .as_str()
            .unwrap_or("The Account refused the export"),
    )
}

/// Send one request to the Account's `/cli` and return its outcome.
fn call(account: &Account, request: &Value) -> Outcome {
    let reply = match account.post("/cli", request.to_string().as_bytes(), &[]) {
        Ok(reply) => reply,
        Err(error) => return error_outcome(&error),
    };
    if reply.status == 200 {
        return serde_json::from_slice::<Outcome>(&reply.body).unwrap_or_else(|_| {
            error_outcome(&CliError::new(
                "storage_unavailable",
                "The Account's answer was not understood",
            ))
        });
    }
    // The Worker's own refusals: not signed in, too many requests, a full
    // quota, an Account being deleted.
    let answer: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
    let code = answer["error"]["code"].as_str().unwrap_or_default();
    let message = answer["error"]["message"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("The Account answered HTTP {}", reply.status));
    error_outcome(&CliError::new(known_code(code), message))
}

/// The codes an Account sends that the CLI names as they are; any other
/// becomes `storage_unavailable`.
fn known_code(code: &str) -> &'static str {
    const KNOWN: [&str; 11] = [
        "not_signed_in",
        "not_trusted",
        "not_found",
        "rate_limited",
        "quota_exceeded",
        "account_deleting",
        "restoring",
        "invalid_input",
        "cross_site",
        "desktop_only",
        "image_elsewhere",
    ];
    KNOWN
        .into_iter()
        .find(|known| *known == code)
        .unwrap_or("storage_unavailable")
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn env(key: Option<&str>, url: Option<&str>) -> Environment {
        Environment {
            agent_key: key.map(OsString::from),
            url: url.map(OsString::from),
            ..Environment::default()
        }
    }

    #[test]
    fn without_a_key_there_is_no_account() {
        assert!(
            Account::find(&env(None, Some("https://a.example")))
                .unwrap()
                .is_none()
        );
        assert!(Account::find(&env(Some(""), None)).unwrap().is_none());
    }

    #[test]
    fn a_key_needs_an_address_and_the_right_shape() {
        let key = "tnk_synthetic0000000000000000000000000000";
        assert_eq!(
            Account::find(&env(Some(key), None)).unwrap_err().code,
            "not_configured"
        );
        assert_eq!(
            Account::find(&env(Some("tns_session"), Some("https://a.example")))
                .unwrap_err()
                .code,
            "not_signed_in"
        );
        let found = Account::find(&env(Some(key), Some("https://a.example/")))
            .unwrap()
            .unwrap();
        assert_eq!(found.origin(), "https://a.example");
        assert_eq!(found.source(), KeySource::Environment);
        assert!(
            !format!("{found:?}").contains(key),
            "the key is never shown"
        );
    }

    #[test]
    fn the_key_never_travels_in_the_clear() {
        for fine in [
            "https://tasknotes.example",
            "https://tasknotes.example:8443",
            "http://127.0.0.1:8787",
            "http://localhost:8787/",
            "http://[::1]:8787",
        ] {
            assert!(origin(fine).is_ok(), "{fine}");
        }
        for wrong in [
            "http://tasknotes.example",
            "http://127.0.0.1.example.com",
            "https://tasknotes.example/path",
            "https://user@tasknotes.example",
            "https://tasknotes.example?x=1",
            "ftp://tasknotes.example",
            "tasknotes.example",
            "https://",
        ] {
            assert_eq!(origin(wrong).unwrap_err().code, "not_configured", "{wrong}");
        }
    }
}
