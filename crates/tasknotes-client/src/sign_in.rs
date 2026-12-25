//! The desktop sign-in (ADR 0017): the system browser does Google, and a
//! one-time code comes back to this Mac's loopback address.
//!
//! 1. [`SignIn::start`] keeps a secret (the verifier), listens on a free
//!    port of 127.0.0.1, and gives the address to open:
//!    `/signin?port=<p>&challenge=<SHA-256 hex of the verifier>`.
//! 2. After Google the Worker sends the browser to
//!    `http://127.0.0.1:<p>/?code=tnc_…`; [`SignIn::finish`] takes it,
//!    answers the browser with a page saying it may close, and trades the
//!    code and the verifier for a device session (`tns_…`). A program that
//!    caught the code but not the verifier gets nothing.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tasknotes_core::directory::AccountInfo;

use crate::remote::{agent, read};
use crate::wire::failure;

/// A device session and the Account it opens.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceSession {
    pub token: String,
    pub account: AccountInfo,
}

/// Why a sign-in ended without a session.
#[derive(Debug)]
pub enum SignInError {
    Cancelled,
    TimedOut,
    /// The browser came back without a code (Google was declined, the
    /// Sign-up Limit, a refusal): the browser page says why.
    NoCode(String),
    Refused(String),
    Io(std::io::Error),
}

impl std::fmt::Display for SignInError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Sign-in was cancelled"),
            Self::TimedOut => f.write_str("Sign-in took too long; start again"),
            Self::NoCode(why) => write!(f, "Sign-in did not finish: {why}"),
            Self::Refused(why) => write!(f, "Sign-in was refused: {why}"),
            Self::Io(error) => write!(f, "Sign-in could not listen for the browser: {error}"),
        }
    }
}

/// A sign-in under way.
pub struct SignIn {
    origin: String,
    listener: TcpListener,
    verifier: String,
    /// The address to open in the system browser.
    pub url: String,
}

impl SignIn {
    pub fn start(origin: &str) -> Result<Self, SignInError> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(SignInError::Io)?;
        let port = listener.local_addr().map_err(SignInError::Io)?.port();
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret)
            .map_err(|e| SignInError::Io(std::io::Error::other(e.to_string())))?;
        let verifier: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        let challenge = tasknotes_core::task_images::sha256_hex(verifier.as_bytes());
        Ok(Self {
            url: format!("{origin}/signin?port={port}&challenge={challenge}"),
            origin: origin.to_owned(),
            listener,
            verifier,
        })
    }

    /// Waits for the browser, at most `limit`, giving up early when
    /// `cancel` is set, then makes the device session.
    pub fn finish(
        self,
        limit: Duration,
        cancel: &AtomicBool,
    ) -> Result<DeviceSession, SignInError> {
        let code = self.wait_for_code(limit, cancel)?;
        let body = serde_json::json!({"code": code, "verifier": self.verifier}).to_string();
        let reply = read(
            agent()
                .post(&format!("{}/v1/device/session", self.origin))
                .header("Content-Type", "application/json")
                .send(body.as_bytes()),
        )
        .map_err(|e| SignInError::Refused(e.to_string()))?;
        if reply.status != 200 {
            return Err(SignInError::Refused(failure(&reply).to_string()));
        }
        serde_json::from_slice(&reply.body).map_err(|e| SignInError::Refused(e.to_string()))
    }

    fn wait_for_code(&self, limit: Duration, cancel: &AtomicBool) -> Result<String, SignInError> {
        self.listener
            .set_nonblocking(true)
            .map_err(SignInError::Io)?;
        let until = Instant::now() + limit;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(SignInError::Cancelled);
            }
            if Instant::now() >= until {
                return Err(SignInError::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(answer) = answer_browser(stream)? {
                        return answer;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(error) => return Err(SignInError::Io(error)),
            }
        }
    }
}

/// Reads one browser request. `None` for anything but the sign-in's own
/// address (a favicon), which is answered 404.
#[allow(clippy::type_complexity)]
fn answer_browser(stream: TcpStream) -> Result<Option<Result<String, SignInError>>, SignInError> {
    stream.set_nonblocking(false).map_err(SignInError::Io)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(SignInError::Io)?;
    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .map_err(SignInError::Io)?;
    let target = line.split_whitespace().nth(1).unwrap_or_default();
    let Some(query) = target.strip_prefix("/?") else {
        respond(&stream, 404, "Not found")?;
        return Ok(None);
    };
    let value = |name: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
            .map(str::to_owned)
    };
    match value("code").filter(|code| code.starts_with("tnc_") && code.len() <= 200) {
        Some(code) => {
            respond(
                &stream,
                200,
                "You're signed in to Tasknotes. You can close this tab and go back to the app.",
            )?;
            Ok(Some(Ok(code)))
        }
        None => {
            respond(
                &stream,
                400,
                "This sign-in did not finish. Go back to Tasknotes and start again.",
            )?;
            Ok(Some(Err(SignInError::NoCode(
                value("error").unwrap_or_else(|| "no code".into()),
            ))))
        }
    }
}

fn respond(mut stream: &TcpStream, status: u16, text: &str) -> Result<(), SignInError> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Tasknotes</title>\
         <body style=\"font:16px -apple-system,system-ui,sans-serif;margin:4rem;\
         color:#e8e6e3;background:#1c1c1e\"><p>{text}</p></body>"
    );
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
        page.len()
    )
    .map_err(SignInError::Io)
}
