//! What the desktop asks of its Account online (ADR 0016): send a Pending
//! Change, read the rows a copy is built from, follow the change feed and
//! fetch an image's bytes. [`HttpRemote`] speaks to the Worker; tests use
//! the core itself in-process.

use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde_json::Value;
use tasknotes_core::commands::{Outcome, RowsPage};
use tasknotes_core::device_copy::PendingChange;
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::wire::{self, Reply, Request};
pub use crate::wire::{FeedMessage, RemoteError};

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

    /// Makes `request` with the device session.
    fn ask(&self, request: Request) -> Result<Reply, RemoteError> {
        let url = format!("{}{}", self.origin, request.path);
        let bearer = self.bearer();
        read(match request.method {
            "GET" => self.agent.get(&url).header("Authorization", bearer).call(),
            _ => self
                .agent
                .post(&url)
                .header("Authorization", bearer)
                .header("Content-Type", request.content_type.unwrap_or_default())
                .send(&request.body[..]),
        })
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

impl Remote for HttpRemote {
    fn send(&self, change: &PendingChange, body: Option<Vec<u8>>) -> Result<Outcome, RemoteError> {
        wire::outcome(&self.ask(wire::send(&self.account, change, body)?)?)
    }

    fn rows(
        &self,
        table: &str,
        after: Option<&Value>,
        limit: u32,
    ) -> Result<RowsPage, RemoteError> {
        wire::rows_page(&self.ask(wire::rows(&self.account, table, after, limit))?)
    }

    fn follow(&self, after: i64) -> Result<Box<dyn Feed>, RemoteError> {
        let url = format!("{}{}", self.origin, wire::feed(&self.account, after))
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
                wire::failure(&Reply {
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
        wire::image_bytes(self.ask(wire::image(&self.account, id))?)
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

impl Feed for SocketFeed {
    fn next(&mut self) -> Result<FeedMessage, RemoteError> {
        loop {
            match self.socket.read() {
                Ok(message) => {
                    self.heard = Instant::now();
                    match message {
                        Message::Text(text) => {
                            return wire::feed_message(&text);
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
