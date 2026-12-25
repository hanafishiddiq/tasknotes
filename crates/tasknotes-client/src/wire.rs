//! How a device speaks to its Account online (ADR 0016), without a network
//! of its own: the requests to make, and what their answers mean. The Mac
//! makes them with [`crate::remote::HttpRemote`], the website with the
//! browser's `fetch` and `WebSocket`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tasknotes_core::commands::{FeedEntry, Outcome, Refusal, RowsPage};
use tasknotes_core::device_copy::PendingChange;

/// Why a request to the Account did not get its answer.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteError {
    /// The network or the Worker could not be reached: try again later.
    Unreachable(String),
    /// Too many requests: try again after this long.
    RateLimited(Duration),
    /// The Account refused the request before running it (a full quota, a
    /// request it could not read). It keeps nothing, so the change goes.
    Refused(Refusal),
    /// The change was read before a Restore: the copy rebuilds.
    Restored,
    /// The device session ended (signed out elsewhere, expired, Account
    /// Deletion): sign in again.
    SignedOut,
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(why) => write!(f, "Tasknotes online could not be reached: {why}"),
            Self::RateLimited(wait) => {
                write!(f, "Too many requests; trying again in {}s", wait.as_secs())
            }
            Self::Refused(refusal) => f.write_str(&refusal.message),
            Self::Restored => f.write_str("Your Account was restored from a Snapshot"),
            Self::SignedOut => f.write_str("This device is no longer signed in"),
        }
    }
}

/// One message of the change feed.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedMessage {
    Entry(FeedEntry),
    /// Everything up to this sequence has been sent.
    CaughtUp(i64),
    /// What the copy lacks is no longer kept, or the Account was restored
    /// (`restored`): rebuild it.
    Resync {
        last_seq: i64,
        restored: bool,
    },
    /// Nothing arrived for a moment; the socket is still open.
    Idle,
}

/// A request to make, its path below the Worker's address.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Request {
    pub method: &'static str,
    pub path: String,
    pub content_type: Option<String>,
    #[serde(skip)]
    pub body: Vec<u8>,
}

/// An answer read whole.
#[derive(Debug, Clone, Default)]
pub struct Reply {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: Vec<u8>,
}

/// Where Account `account` is, below the Worker's address.
pub fn db(account: &str, path: &str) -> String {
    format!("/v1/db/{account}/{path}")
}

/// Sends a Pending Change; an image goes with its bytes.
pub fn send(
    account: &str,
    change: &PendingChange,
    body: Option<Vec<u8>>,
) -> Result<Request, RemoteError> {
    if !change.is_image() {
        return Ok(Request {
            method: "POST",
            path: db(account, "commands"),
            content_type: Some("application/json".into()),
            body: serde_json::to_vec(&change.envelope())
                .map_err(|e| RemoteError::Unreachable(e.to_string()))?,
        });
    }
    let args = &change.args;
    let text = |name: &str| query_value(args[name].as_str().unwrap_or_default());
    Ok(Request {
        method: "POST",
        path: format!(
            "{}?task={}&id={}&client_change_id={}&read_revision={}",
            db(account, "images"),
            text("taskId"),
            text("id"),
            query_value(&change.client_change_id),
            change.read_revision
        ),
        content_type: Some(args["mediaType"].as_str().unwrap_or_default().into()),
        body: body.unwrap_or_default(),
    })
}

/// Reads one page of one table's rows.
pub fn rows(account: &str, table: &str, after: Option<&Value>, limit: u32) -> Request {
    let mut path = format!(
        "{}?table={}&limit={limit}",
        db(account, "rows"),
        query_value(table)
    );
    if let Some(after) = after {
        path.push_str(&format!("&after={}", query_value(&after.to_string())));
    }
    get(path)
}

/// Where the feed after sequence `after` is, for a WebSocket.
pub fn feed(account: &str, after: i64) -> String {
    db(account, &format!("feed?after={after}"))
}

/// Reads an image's bytes.
pub fn image(account: &str, id: &str) -> Request {
    get(db(account, &format!("images/{}", query_value(id))))
}

fn get(path: String) -> Request {
    Request {
        method: "GET",
        path,
        content_type: None,
        body: Vec::new(),
    }
}

#[derive(Deserialize)]
struct Refused {
    error: Refusal,
}

/// A reply that is not a success, as a [`RemoteError`].
pub fn failure(reply: &Reply) -> RemoteError {
    let refusal = serde_json::from_slice::<Refused>(&reply.body)
        .map(|r| r.error)
        .unwrap_or_else(|_| Refusal {
            code: "unavailable".into(),
            message: format!("Tasknotes online answered {}", reply.status),
        });
    match (reply.status, refusal.code.as_str()) {
        (401, _) | (404, "other_account") => RemoteError::SignedOut,
        (_, "database_restored") => RemoteError::Restored,
        (429, _) => RemoteError::RateLimited(Duration::from_secs(reply.retry_after.unwrap_or(5))),
        (500..=599, code) if code != "quota_exceeded" => RemoteError::Unreachable(refusal.message),
        _ => RemoteError::Refused(refusal),
    }
}

fn parse<T: serde::de::DeserializeOwned>(reply: &Reply) -> Result<T, RemoteError> {
    if reply.status != 200 {
        return Err(failure(reply));
    }
    serde_json::from_slice(&reply.body).map_err(|e| RemoteError::Unreachable(e.to_string()))
}

/// The answer to [`send`].
pub fn outcome(reply: &Reply) -> Result<Outcome, RemoteError> {
    parse(reply)
}

/// The answer to [`rows`].
pub fn rows_page(reply: &Reply) -> Result<RowsPage, RemoteError> {
    parse(reply)
}

/// The answer to [`image`].
pub fn image_bytes(reply: Reply) -> Result<Vec<u8>, RemoteError> {
    if reply.status != 200 {
        return Err(failure(&reply));
    }
    Ok(reply.body)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Wire {
    Entry(FeedEntry),
    CaughtUp {
        last_seq: i64,
    },
    Resync {
        last_seq: i64,
        #[serde(default)]
        restored: bool,
    },
}

/// One text message of the feed's WebSocket.
pub fn feed_message(text: &str) -> Result<FeedMessage, RemoteError> {
    match serde_json::from_str::<Wire>(text) {
        Ok(Wire::Entry(entry)) => Ok(FeedMessage::Entry(entry)),
        Ok(Wire::CaughtUp { last_seq }) => Ok(FeedMessage::CaughtUp(last_seq)),
        Ok(Wire::Resync { last_seq, restored }) => Ok(FeedMessage::Resync { last_seq, restored }),
        Err(e) => Err(RemoteError::Unreachable(e.to_string())),
    }
}

/// `text` for a query string.
pub fn query_value(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
