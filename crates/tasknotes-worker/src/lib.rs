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
//! - `POST /v1/db/<id>/images?task=&id=&client_change_id=&read_revision=`
//!   takes an image's bytes (ADR 0012 checks), keeps them in R2 under
//!   `accounts/<id>/images/<image>` and records the image as a command.
//!   `GET /v1/db/<id>/images/<image>` reads them back; `PUT` gives the bytes
//!   of an image a loaded Snapshot names, when they are exactly its own.
//! - `GET /v1/db/<id>/export.json[?private=true]` is the JSON export, with
//!   the images' bytes from R2.
//! - `GET /v1/db/<id>/snapshots` lists the Snapshots (ADR 0020), `POST` takes
//!   a Manual one, `GET /v1/db/<id>/snapshots/<snapshot>` downloads one,
//!   `POST /v1/db/<id>/snapshots/<snapshot>/restore` restores
//!   one after taking a Pre-restore one, and `POST /v1/db/<id>/import` loads
//!   a Snapshot into an Account that holds nothing yet. A Daily Snapshot is
//!   taken before the first change of each day on the Account's calendar.
//!   The list gives each Snapshot's size. One taken under an older schema
//!   is brought forward through the migrations in a new Durable Object of
//!   its own before it is restored or imported (Ticket 08).
//!
//! Every request is signed in (`sign_in`): the website's cookie is the
//! interface `web`, a desktop session `desktop`, an Agent Key `mcp` or
//! `cli`, and each opens its own Account only. The Worker sets the
//! interface, the key's name and the quota in headers of its own, dropping
//! any the client sent. Only the tests' build (`--features dev-token`) also
//! takes `TASKNOTES_DEV_TOKEN` with any interface. Rows and the feed hold
//! every Note, those excluded from AI too, so only the person's own windows
//! (`desktop` and `web`) may read them.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tasknotes_core::audit::Interface;
use tasknotes_core::commands::{Envelope, FeedRead, fed_tables};
use tasknotes_core::directory::Erased;
use tasknotes_core::limits::RateLimit;
use tasknotes_core::snapshot::{Snapshot, SnapshotEntry, SnapshotKind, daily_due, to_prune};
use tasknotes_core::task_images::{StoredImage, TASK_IMAGE_BYTES};
use tasknotes_core::tasks::{TaskError, TaskStore};
use wasm_bindgen::JsValue;
use worker::*;

mod admin;
mod directory;
mod mcp;
mod sign_in;

/// How many feed entries one read takes while catching a socket up.
const FEED_READ: u32 = 500;
/// The largest command envelope taken, in bytes.
const ENVELOPE_MAX: usize = 2 * 1024 * 1024;
/// The largest Snapshot `import` takes, in bytes.
const IMPORT_MAX: usize = 64 * 1024 * 1024;
/// The R2 bucket that keeps image bytes and Snapshots.
const FILES: &str = "FILES";

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let path = req.path();
    match (req.method(), path.as_str()) {
        (Method::Get, "/signin") => return sign_in::start(&req, &env).await,
        (Method::Get, "/auth/callback") => return sign_in::callback(&req, &env).await,
        (Method::Post, "/signout") => return sign_in::sign_out(&req, &env).await,
        (_, "/v1/me") => return sign_in::me(req, &env).await,
        (Method::Post, "/v1/device/session") => return sign_in::device_session(req, &env).await,
        (_, "/v1/keys") => return sign_in::keys(req, &env, None).await,
        _ => {}
    }
    if path == "/mcp" {
        return mcp::serve(req, &env).await;
    }
    if path == "/cli" {
        return mcp::serve_cli(req, &env).await;
    }
    if path == "/privacy" {
        return admin::privacy(&env);
    }
    if path == "/admin" || path.starts_with("/admin/") {
        return admin::serve(req, &env).await;
    }
    if let Some(key_id) = path.strip_prefix("/v1/keys/") {
        return sign_in::keys(req, &env, Some(key_id)).await;
    }
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let ["v1", "db", id, rest @ ..] = parts.as_slice() else {
        return refuse(404, "not_found", "No such address");
    };
    // The remote MCP's one door is `/mcp`, the CLI's `/cli`.
    let Some(route) = Route::of(rest).filter(|route| !matches!(route, Route::Mcp | Route::Cli))
    else {
        return refuse(404, "not_found", "No such address");
    };
    if !valid_account_id(id) {
        return refuse(404, "not_found", "No such database");
    }
    let stub = env.durable_object("ACCOUNT")?.get_by_name(id)?;
    let signed = match sign_in::signed_in(&req, &env).await? {
        Some(Ok(signed)) => signed,
        Some(Err(refusal)) => return Ok(refusal),
        // The tests' own build also takes a local dev token.
        #[cfg(feature = "dev-token")]
        None => {
            if let Some(refusal) = dev_token(&req, &env) {
                return refusal;
            }
            return stub.fetch_with_request(req).await;
        }
        #[cfg(not(feature = "dev-token"))]
        None => return refuse(401, "not_signed_in", "Sign in to continue"),
    };
    // A session opens its own Account's database only.
    // Named as such: a browser signed in to another Account since must not
    // take this for the Account refusing a change it still has to send.
    if signed.account_id != *id {
        return refuse(404, "other_account", "No such database");
    }
    // A feed socket with the website's cookie must come from the website.
    if signed.by_cookie && route == Route::Feed && !sign_in::same_origin(&req, &env) {
        return refuse(
            403,
            "cross_site",
            "This request did not come from Tasknotes itself",
        );
    }
    let response = stub
        .fetch_with_request(as_signed_in(&req, &signed)?)
        .await?;
    sign_in::renewed(response, &signed)
}

/// `req` as the Worker decided it: its interface and Agent Key, whatever
/// the client said.
fn as_signed_in(req: &Request, signed: &sign_in::SignedIn) -> Result<Request> {
    forwarded(req, signed, req.url()?.as_ref())
}

/// `req`, as the Worker decided it, sent on to `url`.
pub(crate) fn forwarded(req: &Request, signed: &sign_in::SignedIn, url: &str) -> Result<Request> {
    let headers = Headers::new();
    for (name, value) in req.headers().entries() {
        if ![INTERFACE_HEADER, KEY_HEADER, KEY_ID_HEADER, QUOTA_HEADER]
            .iter()
            .any(|ours| name.eq_ignore_ascii_case(ours))
        {
            headers.append(&name, &value)?;
        }
    }
    headers.set(INTERFACE_HEADER, signed.interface.as_str())?;
    if let Some(name) = &signed.agent_key {
        // A header carries bytes, a key's name any text.
        headers.set(KEY_HEADER, &URL_SAFE_NO_PAD.encode(name))?;
    }
    if let Some(id) = &signed.agent_key_id {
        headers.set(KEY_ID_HEADER, id)?;
    }
    headers.set(QUOTA_HEADER, &signed.quota_bytes.to_string())?;
    let mut init = RequestInit::new();
    init.with_method(req.method())
        .with_headers(headers)
        .with_body(req.inner().body().map(JsValue::from));
    Request::new_with_init(url, &init)
}

/// 1–64 letters, digits, `-` or `_`.
pub(crate) fn valid_account_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The tests' local dev token (`--features dev-token` only; a deployed
/// Worker has no such code): `None` when the request carries it.
#[cfg(feature = "dev-token")]
fn dev_token(req: &Request, env: &Env) -> Option<Result<Response>> {
    let Ok(secret) = env.secret("TASKNOTES_DEV_TOKEN") else {
        return Some(refuse(401, "not_signed_in", "Sign in to continue"));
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

const INTERFACE_HEADER: &str = "X-Tasknotes-Interface";
/// The Agent Key's name, base64url, set only by the Worker.
const KEY_HEADER: &str = "X-Tasknotes-Agent-Key";
/// The Agent Key's id, set only by the Worker.
const KEY_ID_HEADER: &str = "X-Tasknotes-Agent-Key-Id";
/// The Account's quota in bytes, set only by the Worker from the Directory.
const QUOTA_HEADER: &str = "X-Tasknotes-Quota";
const MINUTE_MS: i64 = 60 * 1000;

/// Compares in time that depends only on the lengths.
pub(crate) fn same_secret(given: &[u8], expected: &[u8]) -> bool {
    given.len() == expected.len()
        && given
            .iter()
            .zip(expected)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// Where a request inside one Account goes: the path after `/v1/db/<id>/`.
#[derive(Debug, PartialEq, Eq)]
enum Route<'a> {
    Commands,
    Rows,
    Feed,
    Images,
    Image(&'a str),
    Export,
    Snapshots,
    Snapshot(&'a str),
    Restore(&'a str),
    Import,
    /// The remote MCP, reached through `/mcp` only.
    Mcp,
    /// The CLI with an Agent Key, reached through `/cli` only.
    Cli,
    #[cfg(feature = "panic-probe")]
    Panic,
}

impl<'a> Route<'a> {
    fn of(rest: &[&'a str]) -> Option<Self> {
        Some(match rest {
            ["commands"] => Self::Commands,
            ["rows"] => Self::Rows,
            ["feed"] => Self::Feed,
            ["images"] => Self::Images,
            ["images", image] => Self::Image(image),
            ["export.json"] => Self::Export,
            ["snapshots"] => Self::Snapshots,
            ["snapshots", snapshot] => Self::Snapshot(snapshot),
            ["snapshots", snapshot, "restore"] => Self::Restore(snapshot),
            ["import"] => Self::Import,
            ["mcp"] => Self::Mcp,
            ["cli"] => Self::Cli,
            #[cfg(feature = "panic-probe")]
            ["panic"] => Self::Panic,
            _ => return None,
        })
    }
}

/// Past a rate limit: 429, with how long to wait.
pub(crate) fn rate_limited(wait: u64) -> Result<Response> {
    let headers = Headers::new();
    headers.set("Content-Type", "application/json")?;
    headers.set("Retry-After", &wait.to_string())?;
    let body = json!({"ok": false, "error": {
        "code": "rate_limited",
        "message": format!("Too many requests; try again in {wait} seconds"),
    }});
    Ok(Response::ok(body.to_string())?
        .with_status(429)
        .with_headers(headers))
}

pub(crate) fn refuse(status: u16, code: &str, message: &str) -> Result<Response> {
    Ok(
        Response::from_json(&json!({"ok": false, "error": {"code": code, "message": message}}))?
            .with_status(status),
    )
}

/// A refusal from the core, with the HTTP status that fits its code.
fn refused(error: &TaskError) -> Result<Response> {
    let status = match error.code() {
        "not_found" => 404,
        "database_restored" | "revision_conflict" | "stale_preview" | "account_not_empty" => 409,
        "desktop_only" | "not_trusted" => 403,
        "storage_unavailable" | "unsupported_schema" | "image_elsewhere" => 503,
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

#[derive(Deserialize)]
struct ImageQuery {
    task: String,
    id: String,
    client_change_id: String,
    read_revision: i64,
}

#[derive(Deserialize)]
struct ExportQuery {
    private: Option<bool>,
}

fn image_key(account: &str, image: &str) -> String {
    format!("accounts/{account}/images/{image}")
}

fn snapshots_prefix(account: &str) -> String {
    format!("accounts/{account}/snapshots/")
}

fn snapshot_key(account: &str, snapshot: &str) -> String {
    format!("{}{snapshot}.json", snapshots_prefix(account))
}

/// A Worker error as a 503 with no detail: R2 or the runtime failed.
fn unavailable(what: &str) -> Result<Response> {
    refuse(503, "storage_unavailable", what)
}

/// Set while a Restore runs: every change waits until it is done.
struct Restoring<'a>(&'a Cell<bool>);

impl Drop for Restoring<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

#[durable_object]
pub struct Account {
    state: State,
    env: Env,
    /// A Restore is running: changes are refused with `restoring` (503).
    restoring: Cell<bool>,
    /// Image ids whose bytes are on their way to R2: a second upload of the
    /// same id waits for the first.
    uploading: RefCell<HashSet<String>>,
    /// The Account's day (`TimeZone::day_of`) whose Daily Snapshot exists.
    daily_done: Cell<Option<i64>>,
    /// The MCP tools, built on the first `/mcp` request.
    mcp_tools: std::cell::OnceCell<Vec<tasknotes_mcp::tools::ToolDef>>,
    /// Writes a minute (`WRITE_LIMIT`, default 600).
    write_limit: RefCell<RateLimit>,
    /// AI requests a minute (`AI_LIMIT`, default 300).
    ai_limit: RefCell<RateLimit>,
    /// The Operator is erasing this Account: nothing more is answered.
    erasing: Cell<bool>,
}

impl Account {
    /// The Account's database, for `interface`, acting for `account`. Until
    /// Ticket 02 the signed-in Account is the database's own.
    fn store(
        &self,
        interface: Interface,
        account: &str,
    ) -> std::result::Result<TaskStore, TaskError> {
        let storage: JsValue = self.state.storage().as_raw().into();
        TaskStore::on_durable_object(storage, interface)?.acting_account(account)
    }

    /// What reads the feed for the open sockets: those belong to the
    /// person's own windows, whoever sent the change they are told about.
    fn feed_reader(&self) -> std::result::Result<TaskStore, TaskError> {
        let storage: JsValue = self.state.storage().as_raw().into();
        TaskStore::on_durable_object(storage, Interface::Web)
    }

    fn files(&self) -> Result<Bucket> {
        self.env.bucket(FILES)
    }

    /// Takes today's Daily Snapshot if the Account has none yet, before the
    /// day's first change. A failure only means the next change tries again.
    async fn daily_snapshot(&self, account: &str) {
        let Ok(store) = self.store(Interface::Desktop, account) else {
            return;
        };
        let Ok(zone) = store.time_zone() else {
            return;
        };
        let now = Date::now().as_millis() as i64;
        let today = zone.day_of(now);
        if self.daily_done.get() == Some(today) {
            return;
        }
        let Ok(taken) = self.list_snapshots(account).await else {
            return;
        };
        if daily_due(&taken, now, &zone)
            && self
                .keep_snapshot(account, &store, SnapshotKind::Daily)
                .await
                .is_err()
        {
            return;
        }
        self.daily_done.set(Some(today));
    }

    /// Takes a Snapshot of `kind`, stores it, then prunes what retention no
    /// longer keeps.
    async fn keep_snapshot(
        &self,
        account: &str,
        store: &TaskStore,
        kind: SnapshotKind,
    ) -> std::result::Result<SnapshotEntry, String> {
        let snapshot = store.take_snapshot().map_err(|e| e.to_string())?;
        let body = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
        let entry = SnapshotEntry::new(kind, snapshot.taken_at).with_size(body.len() as u64);
        self.files()
            .map_err(|e| e.to_string())?
            .put(snapshot_key(account, &entry.id), body)
            .http_metadata(HttpMetadata {
                content_type: Some("application/json".into()),
                ..HttpMetadata::default()
            })
            .execute()
            .await
            .map_err(|e| e.to_string())?;
        if kind != SnapshotKind::PreRestore {
            let zone = store.time_zone().map_err(|e| e.to_string())?;
            let all = self
                .list_snapshots(account)
                .await
                .map_err(|e| e.to_string())?;
            let pruned: Vec<String> = to_prune(&all, &zone)
                .iter()
                .map(|id| snapshot_key(account, id))
                .collect();
            if !pruned.is_empty() {
                let files = self.files().map_err(|e| e.to_string())?;
                files
                    .delete_multiple(pruned)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(entry)
    }

    /// Every stored Snapshot, oldest first.
    async fn list_snapshots(&self, account: &str) -> Result<Vec<SnapshotEntry>> {
        let files = self.files()?;
        let prefix = snapshots_prefix(account);
        let mut entries = Vec::new();
        let mut cursor = None;
        loop {
            let mut list = files.list().prefix(prefix.clone());
            if let Some(cursor) = cursor.take() {
                list = list.cursor(cursor);
            }
            let page = list.execute().await?;
            for object in page.objects() {
                let key = object.key();
                let id = key
                    .strip_prefix(&prefix)
                    .and_then(|name| name.strip_suffix(".json"));
                if let Some(entry) = id.and_then(SnapshotEntry::parse) {
                    entries.push(entry.with_size(object.size()));
                }
            }
            if !page.truncated() {
                break;
            }
            cursor = page.cursor();
        }
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(entries)
    }

    async fn snapshots(&self, req: &Request, account: &str, store: &TaskStore) -> Result<Response> {
        if req.method() == Method::Get {
            return Response::from_json(&json!({"snapshots": self.list_snapshots(account).await?}));
        }
        match self
            .keep_snapshot(account, store, SnapshotKind::Manual)
            .await
        {
            Ok(entry) => Ok(Response::from_json(&entry)?.with_status(201)),
            Err(_) => unavailable("The Snapshot could not be stored"),
        }
    }

    /// One stored Snapshot, as it is kept.
    async fn download_snapshot(&self, account: &str, id: &str) -> Result<Response> {
        let Some(entry) = SnapshotEntry::parse(id) else {
            return refuse(404, "not_found", "No such Snapshot");
        };
        let Some(object) = self
            .files()?
            .get(snapshot_key(account, &entry.id))
            .execute()
            .await?
        else {
            return refuse(404, "not_found", "No such Snapshot");
        };
        let Some(body) = object.body() else {
            return unavailable("The Snapshot could not be read");
        };
        let headers = Headers::new();
        headers.set("Content-Type", "application/json")?;
        Ok(Response::from_bytes(body.bytes().await?)?.with_headers(headers))
    }

    /// Restores Snapshot `id` after keeping a Pre-restore one, while every
    /// change waits; then every copy rebuilds.
    async fn restore(&self, account: &str, id: &str, store: &TaskStore) -> Result<Response> {
        // Refused before the restore holds every change or reads R2.
        if !store.interface().may_restore() {
            return refused(&TaskError::RestoreNotAllowed);
        }
        let Some(entry) = SnapshotEntry::parse(id) else {
            return refuse(404, "not_found", "No such Snapshot");
        };
        let _restoring = Restoring(&self.restoring);
        self.restoring.set(true);
        let Some(object) = self
            .files()?
            .get(snapshot_key(account, &entry.id))
            .execute()
            .await?
        else {
            return refuse(404, "not_found", "No such Snapshot");
        };
        let Some(body) = object.body() else {
            return unavailable("The Snapshot could not be read");
        };
        let Ok(snapshot) = serde_json::from_slice::<Snapshot>(&body.bytes().await?) else {
            return refused(&TaskError::SnapshotNotUsable);
        };
        let snapshot = match self.current_snapshot(snapshot).await? {
            Ok(snapshot) => snapshot,
            Err(refusal) => return Ok(refusal),
        };
        if let Err(error) = store.check_restorable(&snapshot) {
            return refused(&error);
        }
        let desktop = match self.store(Interface::Desktop, account) {
            Ok(desktop) => desktop,
            Err(error) => return refused(&error),
        };
        let pre_restore = match self
            .keep_snapshot(account, &desktop, SnapshotKind::PreRestore)
            .await
        {
            Ok(pre_restore) => pre_restore,
            Err(_) => return unavailable("The Pre-restore Snapshot could not be stored"),
        };
        match store.restore_snapshot(&snapshot, &entry.id) {
            Ok(seq) => {
                self.send_new_entries();
                Response::from_json(&json!({"ok": true, "seq": seq, "pre_restore": pre_restore}))
            }
            Err(error) => refused(&error),
        }
    }

    /// `snapshot` under the current schema: itself when it is, else brought
    /// forward through the migrations (ADR 0020, batch 6 Ticket 08) in a
    /// new Durable Object of its own, since this Account's database cannot
    /// hold a second schema. That one is erased once it answers. A refusal
    /// is answered as the core gives it.
    async fn current_snapshot(
        &self,
        snapshot: Snapshot,
    ) -> Result<std::result::Result<Snapshot, Response>> {
        match snapshot.is_current() {
            Ok(true) => return Ok(Ok(snapshot)),
            Ok(false) => {}
            Err(error) => return Ok(Err(refused(&error)?)),
        }
        let body = serde_json::to_string(&snapshot).map_err(|e| Error::RustError(e.to_string()))?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_body(Some(JsValue::from_str(&body)));
        let stub = self
            .env
            .durable_object("ACCOUNT")?
            .unique_id()?
            .get_stub()?;
        let mut answer = stub
            .fetch_with_request(Request::new_with_init(
                "https://account.internal/internal/bring-forward",
                &init,
            )?)
            .await?;
        let status = answer.status_code();
        let bytes = answer.bytes().await?;
        if status != 200 {
            let headers = Headers::new();
            headers.set("Content-Type", "application/json")?;
            return Ok(Err(Response::from_bytes(bytes)?
                .with_status(status)
                .with_headers(headers)));
        }
        match serde_json::from_slice(&bytes) {
            Ok(current) => Ok(Ok(current)),
            Err(_) => Ok(Err(unavailable(
                "The Snapshot could not be brought forward",
            )?)),
        }
    }

    /// `POST /internal/bring-forward`, answered only by a new Durable
    /// Object the Worker made for it (`current_snapshot`): the Snapshot in
    /// the body under the current schema. It refuses if it holds anything,
    /// and afterwards holds nothing again.
    async fn bring_forward(&self, mut req: Request) -> Result<Response> {
        if self.holds_tables()? {
            return refuse(409, "invalid_input", "This database is in use");
        }
        let body = req.bytes().await?;
        let outcome = match serde_json::from_slice::<Snapshot>(&body) {
            Ok(snapshot) => {
                let storage: JsValue = self.state.storage().as_raw().into();
                tasknotes_core::snapshot::bring_forward_on_durable_object(storage, &snapshot)
            }
            Err(_) => Err(TaskError::SnapshotNotUsable),
        };
        self.state.storage().delete_all().await?;
        match outcome {
            Ok(current) => Response::from_json(&current),
            Err(error) => refused(&error),
        }
    }

    /// Whether any table of ours is in this database.
    fn holds_tables(&self) -> Result<bool> {
        #[derive(Deserialize)]
        struct Left {
            tables: i64,
        }
        let left: Left = self
            .state
            .storage()
            .sql()
            .exec(
                "SELECT count(*) AS tables FROM sqlite_master WHERE type = 'table'
                 AND name NOT LIKE '\\_cf\\_%' ESCAPE '\\' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
                None,
            )?
            .one()?;
        Ok(left.tables != 0)
    }

    /// Loads a Snapshot into an Account that holds nothing yet; its images'
    /// bytes follow with `PUT images/<id>`.
    async fn import(&self, mut req: Request, store: &TaskStore) -> Result<Response> {
        let body = req.bytes().await?;
        if body.len() > IMPORT_MAX {
            return refuse(413, "invalid_input", "The Snapshot is too large");
        }
        if let Some(full) = self.over_quota(&req, store, body.len()) {
            return full;
        }
        let Ok(snapshot) = serde_json::from_slice::<Snapshot>(&body) else {
            return refused(&TaskError::SnapshotNotUsable);
        };
        let snapshot = match self.current_snapshot(snapshot).await? {
            Ok(snapshot) => snapshot,
            Err(refusal) => return Ok(refusal),
        };
        match store.load_snapshot_into_empty(&snapshot) {
            Ok(()) => {
                self.send_new_entries();
                let images: Vec<&str> = snapshot.images.iter().map(|i| i.id.as_str()).collect();
                Response::from_json(&json!({"ok": true, "images": images}))
            }
            Err(error) => refused(&error),
        }
    }

    /// Takes an image's bytes into R2, then records it as a command. Bytes
    /// no row names afterwards (a refusal, or a replay that kept another
    /// id) are taken out again; images are never deleted otherwise.
    async fn add_image(
        &self,
        mut req: Request,
        account: &str,
        store: &TaskStore,
    ) -> Result<Response> {
        let Ok(query) = req.query::<ImageQuery>() else {
            return refuse(
                400,
                "invalid_input",
                "task, id, client_change_id and read_revision are needed",
            );
        };
        let media_type = req.headers().get("Content-Type")?.unwrap_or_default();
        let bytes = req.bytes().await?;
        if bytes.len() > TASK_IMAGE_BYTES {
            return refused(&TaskError::InvalidTaskImage);
        }
        if let Some(full) = self.over_quota(&req, store, bytes.len()) {
            return full;
        }
        let image = match StoredImage::of(&query.id, &query.task, &media_type, &bytes) {
            Ok(image) => image,
            Err(error) => return refused(&error),
        };
        if !self.uploading.borrow_mut().insert(image.id.clone()) {
            return refuse(409, "image_busy", "This image is already being stored");
        }
        let outcome = self
            .store_and_record(account, store, image.clone(), bytes, query)
            .await;
        self.uploading.borrow_mut().remove(&image.id);
        match outcome {
            Ok(Ok(outcome)) => {
                if outcome.seq.is_some() {
                    self.send_new_entries();
                }
                Response::from_json(&outcome)
            }
            Ok(Err(error)) => refused(&error),
            Err(_) => unavailable("The image could not be stored"),
        }
    }

    async fn store_and_record(
        &self,
        account: &str,
        store: &TaskStore,
        image: StoredImage,
        bytes: Vec<u8>,
        query: ImageQuery,
    ) -> Result<std::result::Result<tasknotes_core::commands::Outcome, TaskError>> {
        let files = self.files()?;
        let key = image_key(account, &image.id);
        // An id a row already names keeps the bytes it has.
        let known = store.task_image(&image.id).is_ok();
        if !known {
            files
                .put(key.clone(), bytes)
                .http_metadata(HttpMetadata {
                    content_type: Some(image.media_type.clone()),
                    ..HttpMetadata::default()
                })
                .execute()
                .await?;
        }
        let id = image.id.clone();
        let outcome = store.run_stored_image(image, query.read_revision, query.client_change_id);
        if !known && store.task_image(&id).is_err() {
            files.delete(key).await?;
        }
        Ok(outcome)
    }

    /// `GET`: an image's bytes. `PUT`: the bytes of an image a loaded
    /// Snapshot names, taken only when they are exactly its own.
    async fn image(
        &self,
        mut req: Request,
        account: &str,
        id: &str,
        store: &TaskStore,
    ) -> Result<Response> {
        let image = match store.task_image(id) {
            Ok(image) => image,
            Err(error) => return refused(&error),
        };
        let files = self.files()?;
        let key = image_key(account, &image.id);
        if req.method() == Method::Put {
            let bytes = req.bytes().await?;
            if !image.holds(&bytes) {
                return refused(&TaskError::InvalidTaskImage);
            }
            if let Some(full) = self.over_quota(&req, store, bytes.len()) {
                return full;
            }
            files
                .put(key, bytes)
                .http_metadata(HttpMetadata {
                    content_type: Some(image.media_type.clone()),
                    ..HttpMetadata::default()
                })
                .execute()
                .await?;
            return Ok(Response::empty()?.with_status(204));
        }
        let Some(object) = files.get(key).execute().await? else {
            return refused(&TaskError::TaskImageElsewhere);
        };
        let Some(body) = object.body() else {
            return unavailable("The image could not be read");
        };
        let headers = Headers::new();
        headers.set("Content-Type", &image.media_type)?;
        headers.set("X-Content-Type-Options", "nosniff")?;
        headers.set("Cache-Control", "private, max-age=31536000, immutable")?;
        Ok(Response::from_bytes(body.bytes().await?)?.with_headers(headers))
    }

    /// The JSON export, with every image's bytes read from R2. An image
    /// added while they are read is fetched on the next round.
    async fn export(&self, req: &Request, account: &str, store: &TaskStore) -> Result<Response> {
        let private = req
            .query::<ExportQuery>()
            .ok()
            .and_then(|q| q.private)
            .unwrap_or(false);
        match self.export_document(account, store, private).await? {
            Ok(document) => {
                let headers = Headers::new();
                headers.set("Content-Type", "application/json")?;
                headers.set(
                    "Content-Disposition",
                    "attachment; filename=\"tasknotes-export.json\"",
                )?;
                Ok(Response::from_bytes(document)?.with_headers(headers))
            }
            Err(error) => refused(&error),
        }
    }

    /// The JSON export, every image read from R2 into it.
    async fn export_document(
        &self,
        account: &str,
        store: &TaskStore,
        private: bool,
    ) -> Result<std::result::Result<Vec<u8>, TaskError>> {
        let files = self.files()?;
        let mut bytes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for _round in 0..3 {
            let images = match store.list_task_images() {
                Ok(images) => images,
                Err(error) => return Ok(Err(error)),
            };
            for image in images {
                if bytes.contains_key(&image.id) {
                    continue;
                }
                if let Some(object) = files.get(image_key(account, &image.id)).execute().await?
                    && let Some(body) = object.body()
                {
                    bytes.insert(image.id, body.bytes().await?);
                }
            }
            match store.export_json(private, &|id| bytes.get(id).cloned()) {
                Err(TaskError::TaskImageElsewhere) => continue,
                done => return Ok(done),
            }
        }
        Ok(Err(TaskError::TaskImageElsewhere))
    }

    async fn command(
        &self,
        mut req: Request,
        account: &str,
        store: &TaskStore,
    ) -> Result<Response> {
        let text = req.text().await?;
        if text.len() > ENVELOPE_MAX {
            return refuse(413, "invalid_input", "The command is too large");
        }
        if let Some(full) = self.over_quota(&req, store, text.len()) {
            return full;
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
        let sets_time_zone = envelope.command == "set_time_zone";
        match store.run_command(envelope) {
            Ok(outcome) => {
                if outcome.seq.is_some() {
                    self.send_new_entries();
                }
                if sets_time_zone && outcome.ok {
                    self.tell_directory_time_zone(account, store).await;
                }
                Response::from_json(&outcome)
            }
            Err(error) => refused(&error),
        }
    }

    /// The Directory keeps the zone a device of the Account follows. The
    /// Account's own setting is what counts; a Directory that missed it
    /// learns it at the next change of zone.
    async fn tell_directory_time_zone(&self, account: &str, store: &TaskStore) {
        let Ok(settings) = store.account_settings() else {
            return;
        };
        let call = directory::Call::SetTimeZone {
            id: account.to_owned(),
            zone: settings.time_zone,
        };
        match directory::ask(&self.env, &call).await {
            Ok(Ok(_)) => {}
            Ok(Err(refusal)) => {
                console_error!("the Directory refused the time zone: {}", refusal.message)
            }
            Err(error) => console_error!("the Directory did not take the time zone: {error}"),
        }
    }

    /// One `tasknotes` command from a CLI with an Agent Key: `{"args": […]}`
    /// runs it here as the local CLI would, and `{"export": true}` sends the
    /// JSON export for the CLI to write. The answer is its outcome,
    /// `{exit_code, body}`, whatever the command's own result.
    async fn cli(&self, mut req: Request, account: &str, store: &TaskStore) -> Result<Response> {
        if req.headers().get(KEY_ID_HEADER)?.is_none() {
            return refuse(
                403,
                "not_trusted",
                "The Tasknotes CLI takes an Agent Key only",
            );
        }
        let body = req.bytes().await?;
        if body.len() > ENVELOPE_MAX {
            return refuse(413, "invalid_input", "The command is too large");
        }
        #[derive(serde::Deserialize)]
        struct Call {
            args: Option<Vec<String>>,
            #[serde(default)]
            export: bool,
        }
        let call: Call = match serde_json::from_slice(&body) {
            Ok(call) => call,
            Err(_) => return refuse(400, "invalid_input", "Not a Tasknotes CLI request"),
        };
        let outcome = match (call.args, call.export) {
            (None, true) => match self.export_document(account, store, false).await? {
                Ok(document) => match serde_json::from_slice(&document) {
                    Ok(body) => tasknotes_cli::Outcome { exit_code: 0, body },
                    Err(error) => return Err(Error::RustError(error.to_string())),
                },
                Err(error) => cli_failure(error),
            },
            (Some(args), false) => {
                if tasknotes_cli::writes(&args) {
                    if let Err(wait) = self
                        .write_limit
                        .borrow_mut()
                        .hit("writes", Date::now().as_millis() as i64)
                    {
                        return rate_limited(wait);
                    }
                    if let Some(full) = self.over_quota(&req, store, body.len()) {
                        return full;
                    }
                    self.daily_snapshot(account).await;
                }
                let name = tasknotes_cli::feed_name(&args);
                match store.run_fed(&name, |store| tasknotes_cli::run_in_account(store, &args)) {
                    Ok((outcome, seq)) => {
                        if seq.is_some() {
                            self.send_new_entries();
                        }
                        outcome
                    }
                    Err(error) => cli_failure(error),
                }
            }
            _ => return refuse(400, "invalid_input", "Not a Tasknotes CLI request"),
        };
        let headers = Headers::new();
        headers.set("Content-Type", "application/json")?;
        Ok(Response::ok(serde_json::to_string(&outcome)?)?.with_headers(headers))
    }

    /// One MCP request from an Agent Key (`mcp` module): answered by the
    /// local server's own tools. A tool's change is fed like a command, the
    /// day's Snapshot is taken before one, and the first call through a key
    /// after a Restore is refused with `database_restored`, as the local
    /// server refuses the first call after one.
    async fn mcp(&self, mut req: Request, account: &str, store: &TaskStore) -> Result<Response> {
        let Some(key_id) = req.headers().get(KEY_ID_HEADER)? else {
            return refuse(403, "not_trusted", "Tasknotes MCP takes an Agent Key only");
        };
        let body = req.bytes().await?;
        if body.len() > ENVELOPE_MAX {
            return refuse(413, "invalid_input", "The request is too large");
        }
        let tools = self.mcp_tools.get_or_init(tasknotes_mcp::tools::all);
        if writes(&body, tools) {
            if let Err(wait) = self
                .write_limit
                .borrow_mut()
                .hit("writes", Date::now().as_millis() as i64)
            {
                return rate_limited(wait);
            }
            if let Some(full) = self.over_quota(&req, store, body.len()) {
                return full;
            }
            self.daily_snapshot(account).await;
        }
        let epoch_key = format!("mcp_epoch:{key_id}");
        let last_seen: Option<String> = self.state.storage().get(&epoch_key).await.unwrap_or(None);
        let mut seen = last_seen.clone();
        let mut fed = None;
        let headers = req.headers();
        let answer = tasknotes_mcp::remote::answer(
            |name| headers.get(name).ok().flatten(),
            &body,
            tools,
            |tool, arguments| {
                if let Err(restored) = store.check_restore_epoch(&mut seen) {
                    return tasknotes_cli::contract::failure(&restored.into());
                }
                match store.run_fed(&tool.tool.name, |store| {
                    tasknotes_mcp::envelope(store, tool, arguments)
                }) {
                    Ok((envelope, seq)) => {
                        fed = seq;
                        envelope
                    }
                    Err(error) => tasknotes_cli::contract::failure(&error.into()),
                }
            },
        );
        if let Some(seen) = seen.filter(|seen| last_seen.as_ref() != Some(seen)) {
            self.state.storage().put(&epoch_key, &seen).await?;
        }
        if fed.is_some() {
            self.send_new_entries();
        }
        let out = Headers::new();
        out.set("Content-Type", answer.content_type)?;
        Ok(Response::ok(answer.body)?
            .with_status(answer.status)
            .with_headers(out))
    }

    /// The bytes the Account takes against its quota (ADR 0017, 0020): its
    /// database and its images' bytes, not its Snapshots.
    fn used_bytes(&self, store: &TaskStore) -> i64 {
        let database = self.state.storage().sql().database_size() as i64;
        database + store.task_image_bytes().unwrap_or(0)
    }

    /// A write of `incoming` bytes that would pass the Account's quota is
    /// refused, with a plain message; nothing stored is touched. Without the
    /// Worker's quota header (the tests' dev token) nothing is checked.
    fn over_quota(
        &self,
        req: &Request,
        store: &TaskStore,
        incoming: usize,
    ) -> Option<Result<Response>> {
        let quota: i64 = req.headers().get(QUOTA_HEADER).ok()??.parse().ok()?;
        let incoming = i64::try_from(incoming).unwrap_or(i64::MAX);
        tasknotes_core::limits::quota_refusal(self.used_bytes(store), incoming, quota)
            .map(|message| refuse(507, "quota_exceeded", &message))
    }

    /// `GET /internal/<id>/usage`, for Admin: sizes and counts, no content.
    async fn usage(&self, account: &str) -> Result<Response> {
        let store = match self.store(Interface::Desktop, account) {
            Ok(store) => store,
            Err(error) => return refused(&error),
        };
        let database_bytes = self.state.storage().sql().database_size() as i64;
        let image_bytes = store.task_image_bytes().unwrap_or(0);
        let images = store.list_task_images().map(|i| i.len()).unwrap_or(0);
        let snapshots = self.list_snapshots(account).await?.len();
        // How many Overwritten Versions wait for the person (Ticket 07):
        // a count only, never what they hold.
        let overwritten = store.count_overwritten().unwrap_or(0);
        Response::from_json(&json!({
            "database_bytes": database_bytes,
            "image_bytes": image_bytes,
            "storage_bytes": database_bytes + image_bytes,
            "images": images,
            "snapshots": snapshots,
            "overwritten": overwritten,
        }))
    }

    /// `POST /internal/<id>/erase`, for the Operator's Account Deletion
    /// (ADR 0017): every R2 object under the Account's prefix (image bytes
    /// and Snapshots), its feed sockets, then its whole database. What was
    /// erased is answered in counts, once the prefix lists empty.
    async fn erase(&self, account: &str) -> Result<Response> {
        self.erasing.set(true);
        let database_bytes = self.state.storage().sql().database_size() as i64;
        let files = self.files()?;
        let prefix = format!("accounts/{account}/");
        let images_prefix = format!("{prefix}images/");
        let snapshots = snapshots_prefix(account);
        let mut erased = Erased {
            database_bytes,
            ..Erased::default()
        };
        // A page of up to 1,000 objects a round; an Account holds far
        // fewer, and the check below catches any left behind.
        for _round in 0..10_000 {
            let page = files.list().prefix(prefix.clone()).execute().await?;
            let objects = page.objects();
            if objects.is_empty() {
                break;
            }
            let mut keys = Vec::new();
            for object in objects {
                let key = object.key();
                if key.starts_with(&images_prefix) {
                    erased.images += 1;
                    erased.image_bytes += object.size() as i64;
                } else if key.starts_with(&snapshots) {
                    erased.snapshots += 1;
                }
                keys.push(key);
            }
            files.delete_multiple(keys).await?;
        }
        if !files
            .list()
            .prefix(prefix)
            .execute()
            .await?
            .objects()
            .is_empty()
        {
            self.erasing.set(false);
            return unavailable("Some of the Account's files could not be erased; try again");
        }
        for socket in self.state.get_websockets() {
            let _ = socket.close(Some(4001), Some("Account deleted"));
        }
        self.state.storage().delete_all().await?;
        // Proof that the database is gone, not only its keys: no table of
        // ours is left.
        if self.holds_tables()? {
            self.erasing.set(false);
            return unavailable("The Account's database could not all be erased; try again");
        }
        Response::from_json(&erased)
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
    fn send_new_entries(&self) {
        let reader = self.feed_reader();
        for socket in self.state.get_websockets() {
            let sent = match &reader {
                Ok(reader) => catch_up(reader, &socket),
                Err(error) => Err(Error::RustError(error.to_string())),
            };
            if sent.is_err() {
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
            FeedRead::Resync { last_seq, restored } => {
                socket.send_with_str(
                    json!({"type": "resync", "last_seq": last_seq, "restored": restored})
                        .to_string(),
                )?;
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

/// Whether an MCP request calls a tool that may change something.
fn writes(body: &[u8], tools: &[tasknotes_mcp::tools::ToolDef]) -> bool {
    let Ok(message) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    if message["method"] != "tools/call" {
        return false;
    }
    tools
        .iter()
        .find(|tool| message["params"]["name"] == tool.tool.name.as_ref())
        .is_some_and(|tool| {
            tool.tool
                .annotations
                .as_ref()
                .and_then(|annotations| annotations.read_only_hint)
                != Some(true)
        })
}

/// A refusal as the CLI shows it.
fn cli_failure(error: TaskError) -> tasknotes_cli::Outcome {
    let error = tasknotes_cli::contract::CliError::from(error);
    tasknotes_cli::Outcome {
        exit_code: error.exit_code(),
        body: tasknotes_cli::contract::failure(&error),
    }
}

/// The Agent Key's name the Worker set (base64url), for an AI request.
fn agent_key_of(req: &Request) -> Option<String> {
    let encoded = req.headers().get(KEY_HEADER).ok().flatten()?;
    let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    String::from_utf8(bytes).ok()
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
        Some("web") => Some(Interface::Web),
        Some("cli") => Some(Interface::Cli),
        Some("mcp") => Some(Interface::Mcp),
        Some(_) => None,
    }
}

impl DurableObject for Account {
    fn new(state: State, env: Env) -> Self {
        let write_limit = directory::limit_of(&env, "WRITE_LIMIT", 600);
        let ai_limit = directory::limit_of(&env, "AI_LIMIT", 300);
        // The website asks a quiet feed for a sign of life, since a browser
        // is not told when the network went away. Answered without waking a
        // sleeping object.
        if let Ok(pair) = WebSocketRequestResponsePair::new("ping", "pong") {
            state.set_websocket_auto_response(&pair);
        }
        Self {
            state,
            env,
            restoring: Cell::new(false),
            uploading: RefCell::new(HashSet::new()),
            daily_done: Cell::new(None),
            mcp_tools: std::cell::OnceCell::new(),
            write_limit: RefCell::new(RateLimit::new(write_limit, MINUTE_MS)),
            ai_limit: RefCell::new(RateLimit::new(ai_limit, MINUTE_MS)),
            erasing: Cell::new(false),
        }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        if self.erasing.get() {
            return refuse(404, "not_found", "No such database");
        }
        // The Worker's own questions (Admin's, and bringing an older
        // Snapshot forward in a new object): no public address leads here.
        if let Some(rest) = req.path().strip_prefix("/internal/") {
            return match rest.split('/').collect::<Vec<_>>().as_slice() {
                [account, "usage"] => self.usage(account).await,
                [account, "erase"] if req.method() == Method::Post => self.erase(account).await,
                ["bring-forward"] if req.method() == Method::Post => self.bring_forward(req).await,
                _ => refuse(404, "not_found", "No such address"),
            };
        }
        let Some(interface) = interface_of(&req) else {
            return refuse(400, "invalid_input", "Unknown interface");
        };
        let path = req.path();
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let ["v1", "db", account, rest @ ..] = parts.as_slice() else {
            return refuse(404, "not_found", "No such address");
        };
        let Some(route) = Route::of(rest) else {
            return refuse(404, "not_found", "No such address");
        };
        let account = account.to_string();
        let store =
            match self
                .store(interface, &account)
                .and_then(|store| match agent_key_of(&req) {
                    Some(name) => store.acting_key(&name),
                    None => Ok(store),
                }) {
                Ok(store) => store,
                Err(error) => return refused(&error),
            };
        // The Mac app and the website: the person's own windows.
        let own_device = interface.is_persons_own();
        let method = req.method();
        let changes = method != Method::Get;
        let now = Date::now().as_millis() as i64;
        if matches!(interface, Interface::Mcp | Interface::Cli)
            && let Err(wait) = self.ai_limit.borrow_mut().hit("ai", now)
        {
            return rate_limited(wait);
        }
        if changes
            && !matches!(route, Route::Mcp | Route::Cli)
            && let Err(wait) = self.write_limit.borrow_mut().hit("writes", now)
        {
            return rate_limited(wait);
        }
        if changes && self.restoring.get() {
            return refuse(
                503,
                "restoring",
                "A Restore is running; try again in a moment",
            );
        }
        if changes && matches!(route, Route::Commands | Route::Images) {
            self.daily_snapshot(&account).await;
        }
        match (method, route) {
            #[cfg(feature = "panic-probe")]
            (Method::Post, Route::Panic) => {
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
            (Method::Post, Route::Commands) => self.command(req, &account, &store).await,
            (Method::Post, Route::Mcp) => self.mcp(req, &account, &store).await,
            (Method::Post, Route::Cli) if interface == Interface::Cli => {
                self.cli(req, &account, &store).await
            }
            (Method::Post, Route::Images) => self.add_image(req, &account, &store).await,
            (Method::Get, Route::Export) => self.export(&req, &account, &store).await,
            (Method::Post, Route::Restore(id)) => self.restore(&account, id, &store).await,
            // Rows, the feed, image bytes and Snapshots hold every Note,
            // those excluded from AI too.
            (
                Method::Get,
                Route::Rows | Route::Feed | Route::Image(_) | Route::Snapshots | Route::Snapshot(_),
            )
            | (Method::Put, Route::Image(_))
            | (Method::Post, Route::Snapshots | Route::Import)
                if !own_device =>
            {
                refuse(
                    403,
                    "desktop_only",
                    "Only the person's own devices read or keep every row",
                )
            }
            (Method::Get, Route::Rows) => self.rows(&req, &store),
            (Method::Get, Route::Feed) => self.feed(&req, &store),
            (Method::Get | Method::Put, Route::Image(id)) => {
                let id = id.to_owned();
                self.image(req, &account, &id, &store).await
            }
            (Method::Get | Method::Post, Route::Snapshots) => {
                self.snapshots(&req, &account, &store).await
            }
            (Method::Get, Route::Snapshot(id)) => self.download_snapshot(&account, id).await,
            (Method::Post, Route::Import) => self.import(req, &store).await,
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
