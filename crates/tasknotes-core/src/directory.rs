//! The Directory of Accounts (batch 6, ADR 0017): who has an Account, the
//! Sign-up Limit and the Waitlist, the sign-ins in progress and the
//! sessions. Online it is one Durable Object of its own, apart from every
//! Account's database; natively it is a file, for the tests.
//!
//! - A Google sign-in (an identity the Worker has already checked with
//!   Google) opens the Account with that Google subject id, or creates one
//!   while there are fewer Accounts than the Sign-up Limit. Past the limit it
//!   creates nothing and puts the address on the Waitlist, once.
//! - A session is a random token (`tns_` and 64 hex digits) the client keeps.
//!   The Directory keeps only its SHA-256, so a copy of the Directory signs
//!   no one in. A session used within 30 days keeps going for 30 more.
//! - A sign-in in progress (state, nonce and PKCE verifier) is used once,
//!   within 10 minutes.
//! - A desktop app signs in through the website (ADR 0017): the Worker hands
//!   a one-time code (`tnc_`, a minute, used once) to the app's loopback
//!   port, and the app trades it, with the secret whose SHA-256 it sent at
//!   the start, for a device session. Another program that catches the code
//!   cannot use it.
//! - Agent Keys (ADR 0018) are `tnk_` and 64 random hex digits, shown once,
//!   kept only as SHA-256, named uniquely within their Account, listed with
//!   their last use, and refused at once when revoked.
//!
//! - The Operator (ADR 0017) sets the Sign-up Limit and each Account's
//!   quota, and erases an Account when its owner asks: first its sessions,
//!   keys and sign-in go ([`Directory::begin_account_deletion`], once the
//!   Account's email is typed), then, once its data is erased, the Account
//!   itself ([`Directory::finish_account_deletion`]). Each of these is
//!   kept in the Operator log, which holds counts and ids, never content
//!   or an address.
//!
//! No Task, List or Note is ever here: the Directory knows people, not
//! their content.

use serde::{Deserialize, Serialize};

use crate::db::{Connection, OptionalExtension, Transaction, params};

/// A session not used for this many days is over.
pub const SESSION_DAYS: i64 = 30;
/// How each secret the Directory hands out begins, so a request's token
/// says what it is: a session, a desktop one-time code, an Agent Key.
pub const SESSION_PREFIX: &str = "tns_";
pub const DEVICE_CODE_PREFIX: &str = "tnc_";
pub const AGENT_KEY_PREFIX: &str = "tnk_";
/// Each Account's storage quota until the Operator changes it: 1 GB.
pub const DEFAULT_QUOTA_BYTES: i64 = 1024 * 1024 * 1024;
/// The largest quota the Operator may set: 1 TB.
pub const MAX_QUOTA_BYTES: i64 = 1024 * 1024 * 1024 * 1024;
/// The Sign-up Limit of a new Directory: only the Operator, until a client
/// can use an Account (ADR 0017).
pub const FIRST_SIGNUP_LIMIT: u32 = 1;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const SIGN_IN_MS: i64 = 10 * 60 * 1000;
const DEVICE_CODE_MS: i64 = 60 * 1000;
const KEY_NAME_MAX: usize = 60;
/// A session's expiry and last use are written at most this often, so a
/// busy window does not write the Directory on every request.
const TOUCH_MS: i64 = 60 * 60 * 1000;
const DISPLAY_NAME_MAX: usize = 60;
const SCHEMA_VERSION: i64 = 1;

#[derive(Debug, thiserror::Error)]
pub enum DirectoryError {
    #[error("This Google account has no verified email address")]
    EmailNotVerified,
    #[error("This sign-in has expired; start again")]
    SignInExpired,
    #[error("A display name is 1 to 60 characters, without tabs or line breaks")]
    InvalidDisplayName,
    #[error("No such Account")]
    NoSuchAccount,
    #[error("Not a time zone this Tasknotes knows")]
    InvalidTimeZone,
    #[error("A desktop sign-in names a loopback port from 1024 and a SHA-256 challenge")]
    InvalidDeviceSignIn,
    #[error("An Agent Key's name is 1 to 60 characters, used by no other key of this Account")]
    InvalidKeyName,
    #[error("No such Agent Key")]
    NoSuchKey,
    #[error("A quota is a whole number of bytes, up to 1 TB")]
    InvalidQuota,
    #[error("Type the Account's email exactly to delete it")]
    ConfirmationMismatch,
    #[error("This Account is being deleted")]
    AccountDeleting,
    #[error("This Account's deletion has not been started")]
    DeletionNotStarted,
    #[error("The Directory could not be read or written")]
    Storage(#[from] crate::db::Error),
    #[error("No secure random numbers are available")]
    Random,
}

impl DirectoryError {
    /// The stable code clients match on.
    pub fn code(&self) -> &'static str {
        match self {
            Self::EmailNotVerified => "email_not_verified",
            Self::SignInExpired => "sign_in_expired",
            Self::InvalidDisplayName
            | Self::InvalidDeviceSignIn
            | Self::InvalidKeyName
            | Self::InvalidQuota
            | Self::InvalidTimeZone
            | Self::ConfirmationMismatch
            | Self::DeletionNotStarted => "invalid_input",
            Self::AccountDeleting => "account_deleting",
            Self::NoSuchAccount | Self::NoSuchKey => "not_found",
            Self::Storage(_) | Self::Random => "storage_unavailable",
        }
    }
}

/// Who Google says signed in. The Worker fills it only from an ID token it
/// received from Google itself, with its audience, issuer, expiry and nonce
/// checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleIdentity {
    /// Google's `sub`: stable for the life of the Google account.
    pub subject: String,
    pub email: String,
    pub email_verified: bool,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountInfo {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub time_zone: Option<String>,
    pub created_at: i64,
    pub last_active_at: i64,
    pub quota_bytes: i64,
    /// Set once the Operator has started erasing the Account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleting_at: Option<i64>,
}

/// What erasing an Account would take with it, as the Operator sees it
/// before confirming; the Account's own data is counted by its Durable
/// Object. No content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletionPreview {
    pub account: AccountInfo,
    pub sessions: i64,
    pub agent_keys: i64,
}

/// What was erased with an Account, kept in the Operator log: counts only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Erased {
    pub database_bytes: i64,
    pub images: i64,
    pub image_bytes: i64,
    pub snapshots: i64,
}

/// One entry of the Operator log: what the Operator changed, with ids and
/// counts, never an address or content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperatorLogEntry {
    pub at: i64,
    pub action: String,
    pub account_id: Option<String>,
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SignIn {
    Created(AccountInfo),
    Opened(AccountInfo),
    /// Nothing was created; the address is on the Waitlist.
    Waitlisted {
        limit: u32,
    },
}

impl SignIn {
    pub fn account(&self) -> Option<&AccountInfo> {
        match self {
            Self::Created(account) | Self::Opened(account) => Some(account),
            Self::Waitlisted { .. } => None,
        }
    }

    /// What the person is told when no Account was made for them.
    pub fn refusal(&self) -> Option<String> {
        match self {
            Self::Waitlisted { limit: 1 } => {
                Some("Tasknotes is limited to 1 person for now".into())
            }
            Self::Waitlisted { limit } => {
                Some(format!("Tasknotes is limited to {limit} people for now"))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitlistEntry {
    pub email: String,
    pub added_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// The website's cookie.
    Web,
    /// A desktop app's session, kept in the OS keychain.
    Device,
}

impl SessionKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Device => "device",
        }
    }

    fn parse(kind: &str) -> Self {
        if kind == "device" {
            Self::Device
        } else {
            Self::Web
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub account_id: String,
    pub kind: SessionKind,
    /// The Account's quota, so its writes can be checked without asking
    /// again.
    pub quota_bytes: i64,
}

/// What one Google sign-in carries from its start to Google's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSignIn {
    /// Sent to Google and back; it also names this sign-in here.
    pub state: String,
    /// Google puts it in the ID token, tying the token to this sign-in.
    pub nonce: String,
    /// PKCE: only its SHA-256 goes to Google before the code comes back.
    pub verifier: String,
    /// A desktop app's sign-in.
    pub device: Option<DeviceSignIn>,
}

/// What a desktop app sends to start its sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSignIn {
    /// The app's loopback port, where the one-time code goes.
    pub port: u16,
    /// SHA-256 (lowercase hex) of a secret only the app knows.
    pub challenge: String,
}

impl DeviceSignIn {
    fn check(&self) -> Result<(), DirectoryError> {
        if self.port < 1024 || !is_digest(&self.challenge) {
            return Err(DirectoryError::InvalidDeviceSignIn);
        }
        Ok(())
    }
}

/// An Agent Key as its Account sees it: never its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentKeyInfo {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// Who a request with an Agent Key comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentKeyUse {
    pub account_id: String,
    pub key_id: String,
    pub name: String,
    pub quota_bytes: i64,
}

pub struct Directory {
    conn: Connection,
}

impl Directory {
    /// The Directory in a file (natively: the tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: &std::path::Path) -> Result<Self, DirectoryError> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(crate::tasks::BUSY_TIMEOUT)?;
        Self::with(conn)
    }

    /// The Directory Durable Object's own storage (`ctx.storage`).
    #[cfg(target_arch = "wasm32")]
    pub fn on_durable_object(storage: wasm_bindgen::JsValue) -> Result<Self, DirectoryError> {
        Self::with(crate::db::Database::from_storage(storage).connect()?)
    }

    fn with(conn: Connection) -> Result<Self, DirectoryError> {
        conn.enable_foreign_keys()?;
        conn.write_transaction(migrate)?;
        Ok(Self { conn })
    }

    /// Opens or creates the Account of a Google sign-in, or puts it on the
    /// Waitlist when the Sign-up Limit is reached.
    pub fn sign_in(&self, who: &GoogleIdentity, now: i64) -> Result<SignIn, DirectoryError> {
        if !who.email_verified {
            return Err(DirectoryError::EmailNotVerified);
        }
        let email = who.email.trim().to_lowercase();
        self.conn.write_transaction(|tx| {
            let known: Option<(String, Option<i64>)> = tx
                .query_row(
                    "SELECT id, deleting_at FROM accounts WHERE google_subject = ?1",
                    params![who.subject],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((_, Some(_))) = known {
                return Err(DirectoryError::AccountDeleting);
            }
            if let Some((id, None)) = known {
                tx.execute(
                    "UPDATE accounts SET email = ?2, last_active_at = ?3 WHERE id = ?1",
                    params![id, email, now],
                )?;
                return Ok(SignIn::Opened(account_in(tx, &id)?));
            }
            let accounts: i64 =
                tx.query_row("SELECT count(*) FROM accounts", params![], |row| row.get(0))?;
            if let Some(limit) = signup_limit_in(tx)?
                && accounts >= i64::from(limit)
            {
                tx.execute(
                    "INSERT INTO waitlist (email, added_at) VALUES (?1, ?2)
                     ON CONFLICT(email) DO NOTHING",
                    params![email, now],
                )?;
                return Ok(SignIn::Waitlisted { limit });
            }
            let id = uuid::Uuid::new_v4().to_string();
            let display_name = who
                .name
                .as_deref()
                .and_then(|name| display_name(name).ok())
                .unwrap_or_else(|| email.split('@').next().unwrap_or(&email).to_owned());
            tx.execute(
                "INSERT INTO accounts (id, google_subject, email, display_name,
                     created_at, last_active_at, quota_bytes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                params![
                    id,
                    who.subject,
                    email,
                    display_name,
                    now,
                    DEFAULT_QUOTA_BYTES
                ],
            )?;
            tx.execute("DELETE FROM waitlist WHERE email = ?1", params![email])?;
            Ok(SignIn::Created(account_in(tx, &id)?))
        })
    }

    pub fn account(&self, id: &str) -> Result<AccountInfo, DirectoryError> {
        self.conn.write_transaction(|tx| account_in(tx, id))
    }

    /// Every Account, oldest first.
    pub fn accounts(&self) -> Result<Vec<AccountInfo>, DirectoryError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ACCOUNT_COLUMNS} FROM accounts ORDER BY created_at, id"
        ))?;
        Ok(stmt
            .query_map(params![], account_row)?
            .collect::<Result<_, _>>()?)
    }

    pub fn set_display_name(&self, id: &str, name: &str) -> Result<AccountInfo, DirectoryError> {
        let name = display_name(name)?;
        self.conn.write_transaction(|tx| {
            let changed = tx.execute(
                "UPDATE accounts SET display_name = ?2 WHERE id = ?1",
                params![id, name],
            )?;
            if changed == 0 {
                return Err(DirectoryError::NoSuchAccount);
            }
            account_in(tx, id)
        })
    }

    /// Keeps the time zone a device of the Account follows (`set_time_zone`
    /// in the Account), so the Account's calendar day is known outside it.
    pub fn set_time_zone(&self, id: &str, zone: &str) -> Result<AccountInfo, DirectoryError> {
        if crate::calendar::TimeZone::named(zone).is_none() {
            return Err(DirectoryError::InvalidTimeZone);
        }
        self.conn.write_transaction(|tx| {
            let changed = tx.execute(
                "UPDATE accounts SET time_zone = ?2 WHERE id = ?1",
                params![id, zone],
            )?;
            if changed == 0 {
                return Err(DirectoryError::NoSuchAccount);
            }
            account_in(tx, id)
        })
    }

    /// `None`: no limit.
    pub fn signup_limit(&self) -> Result<Option<u32>, DirectoryError> {
        self.conn.write_transaction(signup_limit_in)
    }

    /// The Operator sets the Sign-up Limit; `None` removes it.
    pub fn set_signup_limit(&self, limit: Option<u32>, now: i64) -> Result<(), DirectoryError> {
        self.conn.write_transaction(|tx| {
            let before = signup_limit_in(tx)?;
            tx.execute(
                "UPDATE directory_meta SET signup_limit = ?1 WHERE id = 1",
                params![limit.map(i64::from)],
            )?;
            log(
                tx,
                now,
                "signup_limit_set",
                None,
                serde_json::json!({"from": before, "to": limit}),
            )
        })
    }

    /// The Operator sets an Account's quota, in bytes. Nothing stored is
    /// touched: only later writes are checked against it.
    pub fn set_quota(&self, id: &str, bytes: i64, now: i64) -> Result<AccountInfo, DirectoryError> {
        if !(0..=MAX_QUOTA_BYTES).contains(&bytes) {
            return Err(DirectoryError::InvalidQuota);
        }
        self.conn.write_transaction(|tx| {
            let before = account_in(tx, id)?;
            tx.execute(
                "UPDATE accounts SET quota_bytes = ?2 WHERE id = ?1",
                params![id, bytes],
            )?;
            log(
                tx,
                now,
                "quota_set",
                Some(id),
                serde_json::json!({"from": before.quota_bytes, "to": bytes}),
            )?;
            account_in(tx, id)
        })
    }

    /// What erasing the Account would take from the Directory.
    pub fn deletion_preview(&self, id: &str) -> Result<DeletionPreview, DirectoryError> {
        self.conn.write_transaction(|tx| {
            let account = account_in(tx, id)?;
            let count = |sql: &str| -> Result<i64, DirectoryError> {
                Ok(tx.query_row(sql, params![id], |row| row.get(0))?)
            };
            Ok(DeletionPreview {
                account,
                sessions: count("SELECT count(*) FROM sessions WHERE account_id = ?1")?,
                agent_keys: count(
                    "SELECT count(*) FROM agent_keys WHERE account_id = ?1 AND revoked_at IS NULL",
                )?,
            })
        })
    }

    /// Starts erasing an Account, once its email is typed exactly (case
    /// and outer spaces aside). Its sessions, desktop codes and Agent Keys
    /// go at once, so nothing reaches its data any more, and its Google
    /// account cannot sign in until the deletion is finished. Started
    /// again, it changes nothing more: an unfinished deletion is retried.
    pub fn begin_account_deletion(
        &self,
        id: &str,
        typed_email: &str,
        now: i64,
    ) -> Result<AccountInfo, DirectoryError> {
        self.conn.write_transaction(|tx| {
            let account = account_in(tx, id)?;
            if typed_email.trim().to_lowercase() != account.email {
                return Err(DirectoryError::ConfirmationMismatch);
            }
            if account.deleting_at.is_some() {
                return Ok(account);
            }
            let sessions = tx.execute("DELETE FROM sessions WHERE account_id = ?1", params![id])?;
            tx.execute(
                "DELETE FROM device_codes WHERE account_id = ?1",
                params![id],
            )?;
            let keys = tx.execute("DELETE FROM agent_keys WHERE account_id = ?1", params![id])?;
            tx.execute(
                "UPDATE accounts SET deleting_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            log(
                tx,
                now,
                "account_deletion_started",
                Some(id),
                serde_json::json!({"sessions": sessions, "agent_keys": keys}),
            )?;
            account_in(tx, id)
        })
    }

    /// Ends an Account's deletion once its data is erased: the Account
    /// goes, and the Operator log keeps what was erased, in counts.
    pub fn finish_account_deletion(
        &self,
        id: &str,
        erased: &Erased,
        now: i64,
    ) -> Result<(), DirectoryError> {
        self.conn.write_transaction(|tx| {
            if account_in(tx, id)?.deleting_at.is_none() {
                return Err(DirectoryError::DeletionNotStarted);
            }
            tx.execute("DELETE FROM accounts WHERE id = ?1", params![id])?;
            log(
                tx,
                now,
                "account_deleted",
                Some(id),
                serde_json::to_value(erased).unwrap_or_default(),
            )
        })
    }

    /// The Operator log, newest first.
    pub fn operator_log(&self, limit: u32) -> Result<Vec<OperatorLogEntry>, DirectoryError> {
        let mut stmt = self.conn.prepare(
            "SELECT at, action, account_id, detail FROM operator_log
             ORDER BY id DESC LIMIT ?1",
        )?;
        Ok(stmt
            .query_map(params![i64::from(limit)], |row| {
                let detail: String = row.get(3)?;
                Ok(OperatorLogEntry {
                    at: row.get(0)?,
                    action: row.get(1)?,
                    account_id: row.get(2)?,
                    detail: serde_json::from_str(&detail).unwrap_or_default(),
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Oldest first.
    pub fn waitlist(&self) -> Result<Vec<WaitlistEntry>, DirectoryError> {
        let mut stmt = self
            .conn
            .prepare("SELECT email, added_at FROM waitlist ORDER BY added_at, email")?;
        Ok(stmt
            .query_map(params![], |row| {
                Ok(WaitlistEntry {
                    email: row.get(0)?,
                    added_at: row.get(1)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Starts a Google sign-in, for the website or for a desktop app.
    pub fn begin_sign_in(
        &self,
        device: Option<DeviceSignIn>,
        now: i64,
    ) -> Result<PendingSignIn, DirectoryError> {
        if let Some(device) = &device {
            device.check()?;
        }
        let pending = PendingSignIn {
            state: random_hex(32)?,
            nonce: random_hex(32)?,
            verifier: random_hex(32)?,
            device,
        };
        self.conn.write_transaction(|tx| {
            tx.execute(
                "DELETE FROM pending_sign_ins WHERE expires_at < ?1",
                params![now],
            )?;
            tx.execute(
                "INSERT INTO pending_sign_ins
                     (state_hash, nonce, verifier, loopback_port, app_challenge, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    hash(&pending.state),
                    pending.nonce,
                    pending.verifier,
                    pending.device.as_ref().map(|device| i64::from(device.port)),
                    pending
                        .device
                        .as_ref()
                        .map(|device| device.challenge.clone()),
                    now + SIGN_IN_MS
                ],
            )?;
            Ok(pending)
        })
    }

    /// The sign-in `state` names, taken so that it is never used again.
    pub fn take_sign_in(&self, state: &str, now: i64) -> Result<PendingSignIn, DirectoryError> {
        self.conn.write_transaction(|tx| {
            let state_hash = hash(state);
            let found = tx
                .query_row(
                    "SELECT nonce, verifier, loopback_port, app_challenge, expires_at
                     FROM pending_sign_ins WHERE state_hash = ?1",
                    params![state_hash],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<i64>>(2)?,
                            row.get::<_, Option<String>>(3)?,
                            row.get::<_, i64>(4)?,
                        ))
                    },
                )
                .optional()?;
            tx.execute(
                "DELETE FROM pending_sign_ins WHERE state_hash = ?1",
                params![state_hash],
            )?;
            match found {
                Some((nonce, verifier, port, challenge, expires_at)) if now <= expires_at => {
                    Ok(PendingSignIn {
                        state: state.to_owned(),
                        nonce,
                        verifier,
                        device: port
                            .and_then(|port| u16::try_from(port).ok())
                            .zip(challenge)
                            .map(|(port, challenge)| DeviceSignIn { port, challenge }),
                    })
                }
                _ => Err(DirectoryError::SignInExpired),
            }
        })
    }

    /// A new session for `account_id`; the token is returned once.
    pub fn start_session(
        &self,
        account_id: &str,
        kind: SessionKind,
        now: i64,
    ) -> Result<String, DirectoryError> {
        let token = format!("{SESSION_PREFIX}{}", random_hex(32)?);
        self.conn.write_transaction(|tx| {
            account_in(tx, account_id)?;
            tx.execute("DELETE FROM sessions WHERE expires_at < ?1", params![now])?;
            tx.execute(
                "INSERT INTO sessions (token_hash, account_id, kind, created_at, used_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
                params![
                    hash(&token),
                    account_id,
                    kind.as_str(),
                    now,
                    now + SESSION_DAYS * DAY_MS
                ],
            )?;
            Ok(token)
        })
    }

    /// The live session `token` names, kept going for another 30 days.
    pub fn session(&self, token: &str, now: i64) -> Result<Option<Session>, DirectoryError> {
        self.conn.write_transaction(|tx| {
            let token_hash = hash(token);
            let found = tx
                .query_row(
                    "SELECT s.account_id, s.kind, s.used_at, s.expires_at, a.quota_bytes
                     FROM sessions s JOIN accounts a ON a.id = s.account_id
                     WHERE s.token_hash = ?1 AND a.deleting_at IS NULL",
                    params![token_hash],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, i64>(4)?,
                        ))
                    },
                )
                .optional()?;
            let Some((account_id, kind, used_at, expires_at, quota_bytes)) = found else {
                return Ok(None);
            };
            if now > expires_at {
                tx.execute(
                    "DELETE FROM sessions WHERE token_hash = ?1",
                    params![token_hash],
                )?;
                return Ok(None);
            }
            if now - used_at >= TOUCH_MS {
                tx.execute(
                    "UPDATE sessions SET used_at = ?2, expires_at = ?3 WHERE token_hash = ?1",
                    params![token_hash, now, now + SESSION_DAYS * DAY_MS],
                )?;
                tx.execute(
                    "UPDATE accounts SET last_active_at = max(last_active_at, ?2) WHERE id = ?1",
                    params![account_id, now],
                )?;
            }
            Ok(Some(Session {
                account_id,
                kind: SessionKind::parse(&kind),
                quota_bytes,
            }))
        })
    }

    /// Signs that session out; an unknown token changes nothing.
    pub fn end_session(&self, token: &str) -> Result<(), DirectoryError> {
        self.conn.write_transaction(|tx| {
            tx.execute(
                "DELETE FROM sessions WHERE token_hash = ?1",
                params![hash(token)],
            )?;
            Ok(())
        })
    }

    /// A one-time code for the desktop app whose challenge started the
    /// sign-in, after Google signed `account_id` in.
    pub fn issue_device_code(
        &self,
        account_id: &str,
        challenge: &str,
        now: i64,
    ) -> Result<String, DirectoryError> {
        if !is_digest(challenge) {
            return Err(DirectoryError::InvalidDeviceSignIn);
        }
        let code = format!("{DEVICE_CODE_PREFIX}{}", random_hex(32)?);
        self.conn.write_transaction(|tx| {
            account_in(tx, account_id)?;
            tx.execute(
                "DELETE FROM device_codes WHERE expires_at < ?1",
                params![now],
            )?;
            tx.execute(
                "INSERT INTO device_codes (code_hash, account_id, challenge, expires_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![hash(&code), account_id, challenge, now + DEVICE_CODE_MS],
            )?;
            Ok(code)
        })
    }

    /// Trades a one-time code and the app's secret for a device session:
    /// the token, and the Account it opens. A wrong secret leaves the code
    /// for the app.
    pub fn redeem_device_code(
        &self,
        code: &str,
        verifier: &str,
        now: i64,
    ) -> Result<(String, AccountInfo), DirectoryError> {
        let code_hash = hash(code);
        let account_id = self.conn.write_transaction(|tx| {
            let found = tx
                .query_row(
                    "SELECT account_id, challenge, expires_at FROM device_codes
                     WHERE code_hash = ?1",
                    params![code_hash],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, i64>(2)?,
                        ))
                    },
                )
                .optional()?;
            match found {
                Some((account_id, challenge, expires_at))
                    if now <= expires_at && hash(verifier) == challenge =>
                {
                    tx.execute(
                        "DELETE FROM device_codes WHERE code_hash = ?1",
                        params![code_hash],
                    )?;
                    Ok(account_id)
                }
                _ => Err(DirectoryError::SignInExpired),
            }
        })?;
        let token = self.start_session(&account_id, SessionKind::Device, now)?;
        Ok((token, self.account(&account_id)?))
    }

    /// A new Agent Key for `account_id`; its secret is returned once.
    pub fn create_agent_key(
        &self,
        account_id: &str,
        name: &str,
        now: i64,
    ) -> Result<(AgentKeyInfo, String), DirectoryError> {
        let name = clean_name(name, KEY_NAME_MAX).ok_or(DirectoryError::InvalidKeyName)?;
        let name = name.as_str();
        let secret = format!("{AGENT_KEY_PREFIX}{}", random_hex(32)?);
        let id = uuid::Uuid::new_v4().to_string();
        self.conn.write_transaction(|tx| {
            account_in(tx, account_id)?;
            let taken: i64 = tx.query_row(
                "SELECT count(*) FROM agent_keys
                 WHERE account_id = ?1 AND name = ?2 AND revoked_at IS NULL",
                params![account_id, name],
                |row| row.get(0),
            )?;
            if taken > 0 {
                return Err(DirectoryError::InvalidKeyName);
            }
            tx.execute(
                "INSERT INTO agent_keys (id, account_id, name, key_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, account_id, name, hash(&secret), now],
            )?;
            Ok(())
        })?;
        Ok((
            AgentKeyInfo {
                id,
                name: name.to_owned(),
                created_at: now,
                last_used_at: None,
            },
            secret,
        ))
    }

    /// The Account's keys that still work, oldest first.
    pub fn agent_keys(&self, account_id: &str) -> Result<Vec<AgentKeyInfo>, DirectoryError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, created_at, last_used_at FROM agent_keys
             WHERE account_id = ?1 AND revoked_at IS NULL ORDER BY created_at, name",
        )?;
        Ok(stmt
            .query_map(params![account_id], |row| {
                Ok(AgentKeyInfo {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    created_at: row.get(2)?,
                    last_used_at: row.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Who `secret` belongs to, if it is a key that still works; its last
    /// use is noted (at most once an hour).
    pub fn agent_key(&self, secret: &str, now: i64) -> Result<Option<AgentKeyUse>, DirectoryError> {
        self.conn.write_transaction(|tx| {
            let found = tx
                .query_row(
                    "SELECT k.id, k.account_id, k.name, k.last_used_at, a.quota_bytes
                     FROM agent_keys k JOIN accounts a ON a.id = k.account_id
                     WHERE k.key_hash = ?1 AND k.revoked_at IS NULL AND a.deleting_at IS NULL",
                    params![hash(secret)],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Option<i64>>(3)?,
                            row.get::<_, i64>(4)?,
                        ))
                    },
                )
                .optional()?;
            let Some((key_id, account_id, name, last_used_at, quota_bytes)) = found else {
                return Ok(None);
            };
            if last_used_at.is_none_or(|used| now - used >= TOUCH_MS) {
                tx.execute(
                    "UPDATE agent_keys SET last_used_at = ?2 WHERE id = ?1",
                    params![key_id, now],
                )?;
            }
            Ok(Some(AgentKeyUse {
                account_id,
                key_id,
                name,
                quota_bytes,
            }))
        })
    }

    /// Revokes one of `account_id`'s keys: it is refused from now on.
    pub fn revoke_agent_key(
        &self,
        account_id: &str,
        key_id: &str,
        now: i64,
    ) -> Result<(), DirectoryError> {
        self.conn.write_transaction(|tx| {
            let changed = tx.execute(
                "UPDATE agent_keys SET revoked_at = ?3
                 WHERE id = ?1 AND account_id = ?2 AND revoked_at IS NULL",
                params![key_id, account_id, now],
            )?;
            if changed == 0 {
                return Err(DirectoryError::NoSuchKey);
            }
            Ok(())
        })
    }
}

fn migrate(tx: &Transaction) -> Result<(), DirectoryError> {
    let version: Option<i64> = if tx.has_table("directory_meta")? {
        tx.query_row(
            "SELECT version FROM directory_meta WHERE id = 1",
            params![],
            |row| row.get(0),
        )
        .optional()?
    } else {
        None
    };
    if version.is_some_and(|version| version >= SCHEMA_VERSION) {
        return Ok(());
    }
    tx.execute_batch(
        "CREATE TABLE directory_meta (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             version INTEGER NOT NULL,
             signup_limit INTEGER CHECK (signup_limit IS NULL OR signup_limit >= 0)
         );
         CREATE TABLE accounts (
             id TEXT PRIMARY KEY CHECK (length(id) BETWEEN 1 AND 64),
             google_subject TEXT NOT NULL UNIQUE CHECK (length(google_subject) BETWEEN 1 AND 255),
             email TEXT NOT NULL CHECK (length(email) BETWEEN 3 AND 320),
             display_name TEXT NOT NULL CHECK (length(display_name) BETWEEN 1 AND 60),
             time_zone TEXT CHECK (time_zone IS NULL OR length(time_zone) BETWEEN 1 AND 64),
             created_at INTEGER NOT NULL,
             last_active_at INTEGER NOT NULL,
             quota_bytes INTEGER NOT NULL CHECK (quota_bytes >= 0),
             deleting_at INTEGER
         );
         CREATE TABLE waitlist (
             email TEXT PRIMARY KEY CHECK (length(email) BETWEEN 3 AND 320),
             added_at INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE sessions (
             token_hash TEXT PRIMARY KEY CHECK (length(token_hash) = 64),
             account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             kind TEXT NOT NULL CHECK (kind IN ('web', 'device')),
             created_at INTEGER NOT NULL,
             used_at INTEGER NOT NULL,
             expires_at INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE INDEX sessions_account ON sessions(account_id);
         CREATE TABLE pending_sign_ins (
             state_hash TEXT PRIMARY KEY CHECK (length(state_hash) = 64),
             nonce TEXT NOT NULL,
             verifier TEXT NOT NULL,
             loopback_port INTEGER CHECK (loopback_port IS NULL OR loopback_port BETWEEN 1024 AND 65535),
             app_challenge TEXT CHECK (app_challenge IS NULL OR length(app_challenge) = 64),
             expires_at INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE device_codes (
             code_hash TEXT PRIMARY KEY CHECK (length(code_hash) = 64),
             account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             challenge TEXT NOT NULL CHECK (length(challenge) = 64),
             expires_at INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE agent_keys (
             id TEXT PRIMARY KEY,
             account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
             key_hash TEXT NOT NULL UNIQUE CHECK (length(key_hash) = 64),
             created_at INTEGER NOT NULL,
             last_used_at INTEGER,
             revoked_at INTEGER
         );
         CREATE UNIQUE INDEX agent_keys_live_name ON agent_keys(account_id, name)
             WHERE revoked_at IS NULL;
         CREATE TABLE operator_log (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             at INTEGER NOT NULL,
             action TEXT NOT NULL CHECK (action IN ('signup_limit_set', 'quota_set',
                 'account_deletion_started', 'account_deleted')),
             account_id TEXT,
             detail TEXT NOT NULL CHECK (json_valid(detail))
         );",
    )?;
    tx.execute(
        "INSERT INTO directory_meta (id, version, signup_limit) VALUES (1, ?1, ?2)",
        params![SCHEMA_VERSION, i64::from(FIRST_SIGNUP_LIMIT)],
    )?;
    Ok(())
}

const ACCOUNT_COLUMNS: &str =
    "id, email, display_name, time_zone, created_at, last_active_at, quota_bytes, deleting_at";

fn account_row(row: &crate::db::Row) -> crate::db::Result<AccountInfo> {
    Ok(AccountInfo {
        id: row.get(0)?,
        email: row.get(1)?,
        display_name: row.get(2)?,
        time_zone: row.get(3)?,
        created_at: row.get(4)?,
        last_active_at: row.get(5)?,
        quota_bytes: row.get(6)?,
        deleting_at: row.get(7)?,
    })
}

/// One entry of the Operator log. `detail` holds counts and ids only.
fn log(
    tx: &Transaction,
    now: i64,
    action: &str,
    account_id: Option<&str>,
    detail: serde_json::Value,
) -> Result<(), DirectoryError> {
    tx.execute(
        "INSERT INTO operator_log (at, action, account_id, detail) VALUES (?1, ?2, ?3, ?4)",
        params![now, action, account_id, detail.to_string()],
    )?;
    Ok(())
}

fn account_in(tx: &Transaction, id: &str) -> Result<AccountInfo, DirectoryError> {
    tx.query_row(
        &format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = ?1"),
        params![id],
        account_row,
    )
    .optional()?
    .ok_or(DirectoryError::NoSuchAccount)
}

fn signup_limit_in(tx: &Transaction) -> Result<Option<u32>, DirectoryError> {
    let limit: Option<i64> = tx.query_row(
        "SELECT signup_limit FROM directory_meta WHERE id = 1",
        params![],
        |row| row.get(0),
    )?;
    Ok(limit.map(|limit| u32::try_from(limit).unwrap_or(u32::MAX)))
}

fn display_name(name: &str) -> Result<String, DirectoryError> {
    clean_name(name, DISPLAY_NAME_MAX).ok_or(DirectoryError::InvalidDisplayName)
}

/// A name a person typed, trimmed: 1 to `max` characters, none of them a
/// control character. A display name and an Agent Key's name follow it.
fn clean_name(name: &str, max: usize) -> Option<String> {
    let name = name.trim();
    let fits = (1..=max).contains(&name.chars().count());
    (fits && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

/// SHA-256 of a secret, lowercase hex: what the Directory keeps of it.
fn hash(secret: &str) -> String {
    crate::task_images::sha256_hex(secret.as_bytes())
}

/// `bytes` secure random bytes as lowercase hex.
fn random_hex(bytes: usize) -> Result<String, DirectoryError> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|_| DirectoryError::Random)?;
    Ok(hex(&buf))
}

/// 64 lowercase hex digits: a SHA-256.
fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
