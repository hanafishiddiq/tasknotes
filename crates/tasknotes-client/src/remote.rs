//! What the desktop asks of its Account online (ADR 0016): send a Pending
//! Change, read the rows a copy is built from, follow the change feed and
//! fetch an image's bytes. [`HttpRemote`] speaks to the Worker; tests use
//! the core itself in-process.

use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use tasknotes_core::commands::{FeedEntry, Outcome, Refusal, RowsPage};
use tasknotes_core::device_copy::PendingChange;
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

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
            Self::SignedOut => f.write_str("This Mac is no longer signed in"),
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

/// An open feed, read one message at a time.
pub trait Feed: Send {
    fn next(&mut self) -> Result<FeedMessage, RemoteError>;
}

/// The Account, as the desktop reaches it.
pub trait Remote: Send + Sync {
    /// Sends a Pending Change; an image goes with its bytes.
    fn send(&self, change: &PendingChange, body: Option<Vec<u8>>) -> Result<Outcome, RemoteError>;
    /// One page of one table's rows.
    fn rows(&self, table: &str, after: Option<&Value>, limit: u32)
    -> Result<RowsPage, RemoteError>;
    /// The feed after sequence `after`.
    fn follow(&self, after: i64) -> Result<Box<dyn Feed>, RemoteError>;
    /// An image's bytes.
    fn image(&self, id: &str) -> Result<Vec<u8>, RemoteError>;
}

/// The longest answer read, in bytes: a page of rows, or an image.
const ANSWER_MAX: u64 = 16 * 1024 * 1024;
/// How long one request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How often the feed socket wakes to see whether it should stop.
const FEED_TICK: Duration = Duration::from_millis(500);
/// A ping after this much quiet, and the socket counts as lost after
/// twice as much with nothing heard.
const FEED_PING: Duration = Duration::from_secs(10);

/// The Worker at `origin`, for Account `account`, with a device session.
pub struct HttpRemote {
    origin: String,
    account: String,
    token: String,
    agent: ureq::Agent,
}

impl HttpRemote {
    pub fn new(origin: &str, account: &str, token: &str) -> Self {
        Self {
            origin: origin.to_owned(),
            account: account.to_owned(),
            token: token.to_owned(),
            agent: agent(),
        }
    }

    fn db(&self, path: &str) -> String {
        format!("{}/v1/db/{}/{path}", self.origin, self.account)
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token)
    }
}

/// An HTTP client that reads refusals instead of treating them as errors.
pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .into()
}

/// An answer read whole.
pub(crate) struct Reply {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: Vec<u8>,
}

pub(crate) fn read(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Reply, RemoteError> {
    let mut response = response.map_err(|e| RemoteError::Unreachable(e.to_string()))?;
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let body = response
        .body_mut()
        .with_config()
        .limit(ANSWER_MAX)
        .read_to_vec()
        .map_err(|e| RemoteError::Unreachable(e.to_string()))?;
    Ok(Reply {
        status: response.status().as_u16(),
        retry_after,
        body,
    })
}

#[derive(Deserialize)]
struct Refused {
    error: Refusal,
}

/// A reply that is not a success, as a [`RemoteError`].
pub(crate) fn failure(reply: &Reply) -> RemoteError {
    let refusal = serde_json::from_slice::<Refused>(&reply.body)
        .map(|r| r.error)
        .unwrap_or_else(|_| Refusal {
            code: "unavailable".into(),
            message: format!("Tasknotes online answered {}", reply.status),
        });
    match (reply.status, refusal.code.as_str()) {
        (401, _) => RemoteError::SignedOut,
        (_, "database_restored") => RemoteError::Restored,
        (429, _) => RemoteError::RateLimited(Duration::from_secs(reply.retry_after.unwrap_or(5))),
        (500..=599, code) if code != "quota_exceeded" => RemoteError::Unreachable(refusal.message),
        _ => RemoteError::Refused(refusal),
    }
}

fn parse<T: serde::de::DeserializeOwned>(reply: Reply) -> Result<T, RemoteError> {
    if reply.status != 200 {
        return Err(failure(&reply));
    }
    serde_json::from_slice(&reply.body).map_err(|e| RemoteError::Unreachable(e.to_string()))
}

/// `text` for a query string.
pub(crate) fn query_value(text: &str) -> String {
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

impl Remote for HttpRemote {
    fn send(&self, change: &PendingChange, body: Option<Vec<u8>>) -> Result<Outcome, RemoteError> {
        let reply = if change.is_image() {
            let args = &change.args;
            let text = |name: &str| query_value(args[name].as_str().unwrap_or_default());
            let url = format!(
                "{}?task={}&id={}&client_change_id={}&read_revision={}",
                self.db("images"),
                text("taskId"),
                text("id"),
                query_value(&change.client_change_id),
                change.read_revision
            );
            read(
                self.agent
                    .post(&url)
                    .header("Authorization", self.bearer())
                    .header(
                        "Content-Type",
                        args["mediaType"].as_str().unwrap_or_default(),
                    )
                    .send(&body.unwrap_or_default()[..]),
            )?
        } else {
            let envelope = serde_json::to_vec(&change.envelope())
                .map_err(|e| RemoteError::Unreachable(e.to_string()))?;
            read(
                self.agent
                    .post(&self.db("commands"))
                    .header("Authorization", self.bearer())
                    .header("Content-Type", "application/json")
                    .send(&envelope[..]),
            )?
        };
        parse(reply)
    }

    fn rows(
        &self,
        table: &str,
        after: Option<&Value>,
        limit: u32,
    ) -> Result<RowsPage, RemoteError> {
        let mut url = format!(
            "{}?table={}&limit={limit}",
            self.db("rows"),
            query_value(table)
        );
        if let Some(after) = after {
            url.push_str(&format!("&after={}", query_value(&after.to_string())));
        }
        parse(read(
            self.agent
                .get(&url)
                .header("Authorization", self.bearer())
                .call(),
        )?)
    }

    fn follow(&self, after: i64) -> Result<Box<dyn Feed>, RemoteError> {
        let url = self
            .db(&format!("feed?after={after}"))
            .replacen("http", "ws", 1);
        let mut request = url
            .into_client_request()
            .map_err(|e| RemoteError::Unreachable(e.to_string()))?;
        request.headers_mut().insert(
            "Authorization",
            self.bearer().parse().map_err(|_| RemoteError::SignedOut)?,
        );
        let (socket, _) = tungstenite::connect(request).map_err(|error| match error {
            tungstenite::Error::Http(response) => {
                let body = response.body().clone().unwrap_or_default();
                failure(&Reply {
                    status: response.status().as_u16(),
                    retry_after: None,
                    body,
                })
            }
            other => RemoteError::Unreachable(other.to_string()),
        })?;
        set_tick(&socket);
        Ok(Box::new(SocketFeed {
            socket,
            heard: Instant::now(),
            pinged: Instant::now(),
        }))
    }

    fn image(&self, id: &str) -> Result<Vec<u8>, RemoteError> {
        let reply = read(
            self.agent
                .get(&self.db(&format!("images/{}", query_value(id))))
                .header("Authorization", self.bearer())
                .call(),
        )?;
        if reply.status != 200 {
            return Err(failure(&reply));
        }
        Ok(reply.body)
    }
}

/// Wakes the socket's reads every `FEED_TICK`.
fn set_tick(socket: &WebSocket<MaybeTlsStream<TcpStream>>) {
    let stream = match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => stream,
        MaybeTlsStream::Rustls(stream) => stream.get_ref(),
        _ => return,
    };
    let _ = stream.set_read_timeout(Some(FEED_TICK));
}

struct SocketFeed {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    heard: Instant,
    pinged: Instant,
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

impl Feed for SocketFeed {
    fn next(&mut self) -> Result<FeedMessage, RemoteError> {
        loop {
            match self.socket.read() {
                Ok(message) => {
                    self.heard = Instant::now();
                    match message {
                        Message::Text(text) => {
                            return match serde_json::from_str::<Wire>(&text) {
                                Ok(Wire::Entry(entry)) => Ok(FeedMessage::Entry(entry)),
                                Ok(Wire::CaughtUp { last_seq }) => {
                                    Ok(FeedMessage::CaughtUp(last_seq))
                                }
                                Ok(Wire::Resync { last_seq, restored }) => {
                                    Ok(FeedMessage::Resync { last_seq, restored })
                                }
                                Err(e) => Err(RemoteError::Unreachable(e.to_string())),
                            };
                        }
                        Message::Close(frame) => {
                            return Err(RemoteError::Unreachable(format!(
                                "the feed closed{}",
                                frame.map(|f| format!(": {}", f.reason)).unwrap_or_default()
                            )));
                        }
                        _ => continue,
                    }
                }
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if self.heard.elapsed() > FEED_PING * 2 {
                        return Err(RemoteError::Unreachable("the feed went quiet".into()));
                    }
                    if self.heard.elapsed() > FEED_PING && self.pinged.elapsed() > FEED_PING {
                        self.pinged = Instant::now();
                        self.socket
                            .send(Message::Ping(Vec::new().into()))
                            .map_err(|e| RemoteError::Unreachable(e.to_string()))?;
                    }
                    return Ok(FeedMessage::Idle);
                }
                Err(error) => return Err(RemoteError::Unreachable(error.to_string())),
            }
        }
    }
}

impl Drop for SocketFeed {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}
