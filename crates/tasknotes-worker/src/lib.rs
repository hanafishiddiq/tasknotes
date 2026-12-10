//! The Tasknotes Worker (batch 6, ADR 0015 and 0016): each Account's
//! database is a SQLite-backed Durable Object running `tasknotes-core`.
//! The Worker only routes; every rule is the core's.
//!
//! - `POST /v1/db/<id>/commands` runs one command envelope and answers its
//!   outcome (`tasknotes_core::commands`).
//! - `GET /v1/db/<id>/rows` lists the tables a copy is built from, and
//!   `GET /v1/db/<id>/rows?table=<t>&after=<key>&limit=<n>` reads one page.
//! - `GET /v1/db/<id>/feed?after=<seq>` is a hibernating WebSocket that sends
//!   every feed entry after `seq`, one message each, then each new one.
//!
//! Sign-in is a stub until Ticket 02: a bearer token equal to the
//! `TASKNOTES_DEV_TOKEN` secret, and the interface named by the
//! `X-Tasknotes-Interface` header (`desktop`, the default, `cli` or `mcp`).
//! Rows and the feed hold every Note, those excluded from AI too, so only
//! the person's own devices (`desktop`) may read them.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tasknotes_core::audit::Interface;
use tasknotes_core::commands::{Envelope, FeedRead, fed_tables};
use tasknotes_core::tasks::{TaskError, TaskStore};
use wasm_bindgen::JsValue;
use worker::*;

/// How many feed entries one read takes while catching a socket up.
const FEED_READ: u32 = 500;
/// The largest command envelope taken, in bytes.
const ENVELOPE_MAX: usize = 2 * 1024 * 1024;

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let path = req.path();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let ["v1", "db", id, action] = parts.as_slice() else {
        return refuse(404, "not_found", "No such address");
    };
    let known = matches!(*action, "commands" | "rows" | "feed")
        || (cfg!(feature = "panic-probe") && *action == "panic");
    if !known {
        return refuse(404, "not_found", "No such address");
    }
    if !valid_account_id(id) {
        return refuse(404, "not_found", "No such database");
    }
    if let Some(refusal) = signed_in(&req, &env) {
        return refusal;
    }
    let stub = env.durable_object("ACCOUNT")?.get_by_name(id)?;
    stub.fetch_with_request(req).await
}

/// 1–64 letters, digits, `-` or `_`.
fn valid_account_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The sign-in stub: `None` when the request carries the dev token.
fn signed_in(req: &Request, env: &Env) -> Option<Result<Response>> {
    let Ok(secret) = env.secret("TASKNOTES_DEV_TOKEN") else {
        return Some(refuse(
            503,
            "not_configured",
            "Sign-in is not configured on this Worker",
        ));
    };
    let expected = secret.to_string();
    if expected.len() < 32 {
        return Some(refuse(
            503,
            "not_configured",
            "The sign-in token is too short",
        ));
    }
    let given = req
        .headers()
        .get("Authorization")
        .ok()
        .flatten()
        .and_then(|value| value.strip_prefix("Bearer ").map(str::to_owned))
        .unwrap_or_default();
    if same_secret(given.as_bytes(), expected.as_bytes()) {
        None
    } else {
        Some(refuse(401, "not_signed_in", "Sign in to continue"))
    }
}

/// Compares in time that depends only on the lengths.
fn same_secret(given: &[u8], expected: &[u8]) -> bool {
    given.len() == expected.len()
        && given
            .iter()
            .zip(expected)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

fn refuse(status: u16, code: &str, message: &str) -> Result<Response> {
    Ok(
        Response::from_json(&json!({"ok": false, "error": {"code": code, "message": message}}))?
            .with_status(status),
    )
}

/// A refusal from the core, with the HTTP status that fits its code.
fn refused(error: &TaskError) -> Result<Response> {
    let status = match error.code() {
        "not_found" => 404,
        "database_restored" | "revision_conflict" | "stale_preview" => 409,
        "desktop_only" | "not_trusted" => 403,
        "storage_unavailable" | "unsupported_schema" => 503,
        _ => 400,
    };
    refuse(status, error.code(), &error.to_string())
}

/// Where a feed socket has read to. Kept on the socket, so it survives the
/// Durable Object hibernating between messages.
#[derive(Serialize, Deserialize)]
struct Cursor {
    after: i64,
}

#[derive(Deserialize)]
struct RowsQuery {
    table: Option<String>,
    after: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct FeedQuery {
    after: Option<i64>,
}

#[durable_object]
pub struct Account {
    state: State,
}

impl Account {
    fn store(&self, interface: Interface) -> std::result::Result<TaskStore, TaskError> {
        let storage: JsValue = self.state.storage().as_raw().into();
        TaskStore::on_durable_object(storage, interface)
    }

    async fn command(&self, mut req: Request, store: TaskStore) -> Result<Response> {
        let text = req.text().await?;
        if text.len() > ENVELOPE_MAX {
            return refuse(413, "invalid_input", "The command is too large");
        }
        let envelope: Envelope = match serde_json::from_str(&text) {
            Ok(envelope) => envelope,
            Err(error) => {
                return refuse(
                    400,
                    "invalid_input",
                    &format!("Not a command envelope: {error}"),
                );
            }
        };
        match store.run_command(envelope) {
            Ok(outcome) => {
                if outcome.seq.is_some() {
                    self.send_new_entries(&store);
                }
                Response::from_json(&outcome)
            }
            Err(error) => refused(&error),
        }
    }

    fn rows(&self, req: &Request, store: &TaskStore) -> Result<Response> {
        let query: RowsQuery = match req.query() {
            Ok(query) => query,
            Err(_) => return refuse(400, "invalid_input", "Unreadable query"),
        };
        let Some(table) = query.table else {
            let last_seq = match store.feed_last_seq() {
                Ok(seq) => seq,
                Err(error) => return refused(&error),
            };
            return Response::from_json(&json!({"tables": fed_tables(), "last_seq": last_seq}));
        };
        let after: Option<Value> = match query.after.as_deref().map(serde_json::from_str) {
            None => None,
            Some(Ok(key)) => Some(key),
            Some(Err(_)) => return refuse(400, "invalid_cursor", "after must be a key in JSON"),
        };
        match store.rows_page(&table, after.as_ref(), query.limit.unwrap_or(100)) {
            Ok(page) => Response::from_json(&page),
            Err(error) => refused(&error),
        }
    }

    /// Accepts a hibernating socket and sends it every entry after `after`
    /// before this request ends: no command runs in between, so the next
    /// entry it gets is exactly the one after.
    fn feed(&self, req: &Request, store: &TaskStore) -> Result<Response> {
        let is_upgrade = req
            .headers()
            .get("Upgrade")
            .ok()
            .flatten()
            .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
        if !is_upgrade {
            return refuse(426, "invalid_input", "The feed is a WebSocket");
        }
        let after = match req.query::<FeedQuery>() {
            Ok(FeedQuery { after: Some(after) }) => after,
            Ok(FeedQuery { after: None }) => 0,
            Err(_) => return refuse(400, "invalid_cursor", "after must be a feed sequence"),
        };
        // Refuse a position the feed never gave before upgrading.
        if let Err(error) = store.feed_after(after, 1) {
            return refused(&error);
        }
        let pair = WebSocketPair::new()?;
        self.state.accept_web_socket(&pair.server);
        pair.server.serialize_attachment(Cursor { after })?;
        if catch_up(store, &pair.server).is_ok() {
            let last_seq = store.feed_last_seq().unwrap_or(after);
            let _ = pair
                .server
                .send_with_str(json!({"type": "caught_up", "last_seq": last_seq}).to_string());
        } else {
            let _ = pair
                .server
                .close(Some(1011), Some("The feed could not be read"));
        }
        Response::from_websocket(pair.client)
    }

    /// After a command: every open socket gets what it has not had yet.
    fn send_new_entries(&self, store: &TaskStore) {
        for socket in self.state.get_websockets() {
            if catch_up(store, &socket).is_err() {
                let _ = socket.close(Some(1011), Some("The feed could not be read"));
            }
        }
    }
}

/// Sends `socket` every entry after its cursor, one message each, moving
/// the cursor as it goes. A reader that is too far behind, or from before a
/// Restore, gets `resync` and the socket closes: it rebuilds its copy from
/// `rows` and opens the feed again.
fn catch_up(store: &TaskStore, socket: &WebSocket) -> Result<()> {
    let Some(Cursor { mut after }) = socket.deserialize_attachment::<Cursor>()? else {
        return Err(Error::RustError("a feed socket without a cursor".into()));
    };
    loop {
        let read = store
            .feed_after(after, FEED_READ)
            .map_err(|error| Error::RustError(error.to_string()))?;
        match read {
            FeedRead::Entries { entries, last_seq } => {
                let Some(last) = entries.last().map(|entry| entry.seq) else {
                    return Ok(());
                };
                for entry in &entries {
                    let mut message = serde_json::to_value(entry)
                        .map_err(|error| Error::RustError(error.to_string()))?;
                    message["type"] = json!("entry");
                    socket.send_with_str(message.to_string())?;
                }
                after = last;
                socket.serialize_attachment(Cursor { after })?;
                if after >= last_seq {
                    return Ok(());
                }
            }
            FeedRead::Resync { last_seq } => {
                socket
                    .send_with_str(json!({"type": "resync", "last_seq": last_seq}).to_string())?;
                socket.close(Some(4000), Some("resync"))?;
                return Ok(());
            }
        }
    }
}

#[cfg(feature = "panic-probe")]
fn sql_probe(state: &State) -> tasknotes_core::db::Connection {
    let storage: JsValue = state.storage().as_raw().into();
    tasknotes_core::db::Database::from_storage(storage)
        .connect()
        .expect("a Durable Object connection")
}

fn interface_of(req: &Request) -> Option<Interface> {
    match req
        .headers()
        .get("X-Tasknotes-Interface")
        .ok()
        .flatten()
        .as_deref()
    {
        None | Some("desktop") => Some(Interface::Desktop),
        Some("cli") => Some(Interface::Cli),
        Some("mcp") => Some(Interface::Mcp),
        Some(_) => None,
    }
}

impl DurableObject for Account {
    fn new(state: State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        let Some(interface) = interface_of(&req) else {
            return refuse(400, "invalid_input", "Unknown interface");
        };
        let store = match self.store(interface) {
            Ok(store) => store,
            Err(error) => return refused(&error),
        };
        let path = req.path();
        let action = path.rsplit('/').next().unwrap_or_default().to_owned();
        let own_device = interface == Interface::Desktop;
        match (req.method(), action.as_str()) {
            #[cfg(feature = "panic-probe")]
            (Method::Post, "panic") => {
                // Inside a transaction, as a bug in the core would be.
                let conn = sql_probe(&self.state);
                conn.write_transaction(|tx| -> std::result::Result<(), TaskError> {
                    tx.execute(
                        "UPDATE feed_state SET last_seq = last_seq + 1000 WHERE id = 1",
                        tasknotes_core::db::params![],
                    )?;
                    panic!("panic probe")
                })
                .map_or_else(|error| refused(&error), |()| Response::empty())
            }
            (Method::Post, "commands") => self.command(req, store).await,
            (Method::Get, "rows" | "feed") if !own_device => refuse(
                403,
                "desktop_only",
                "Only the person's own devices read every row",
            ),
            (Method::Get, "rows") => self.rows(&req, &store),
            (Method::Get, "feed") => self.feed(&req, &store),
            _ => refuse(405, "invalid_input", "That method is not used here"),
        }
    }

    async fn websocket_message(
        &self,
        _socket: WebSocket,
        _message: WebSocketIncomingMessage,
    ) -> Result<()> {
        // The feed only sends; changes arrive as commands.
        Ok(())
    }

    async fn websocket_close(
        &self,
        socket: WebSocket,
        code: usize,
        _reason: String,
        _was_clean: bool,
    ) -> Result<()> {
        let code = u16::try_from(code)
            .ok()
            .filter(|code| (1000..5000).contains(code) && ![1005, 1006, 1015].contains(code))
            .unwrap_or(1000);
        let _ = socket.close(Some(code), Some("closed"));
        Ok(())
    }

    async fn websocket_error(&self, _socket: WebSocket, _error: Error) -> Result<()> {
        Ok(())
    }
}
