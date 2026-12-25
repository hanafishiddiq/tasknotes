//! The core in the website's Web Worker (batch 6, Ticket 04; ADR 0016).
//!
//! The website reads and writes a Device Copy exactly as the Mac does: the
//! same core, the same engine ([`tasknotes_client::engine`]) and the same
//! window commands ([`tasknotes_client::window`]). This crate only fits
//! them into a browser: SQLite's file goes into the origin private file
//! system when the browser lends it one, or into memory, and each step of
//! the engine is a call that never waits. The worker's script does the
//! waiting: `fetch`, the feed's `WebSocket` and the timers.
#![cfg(target_arch = "wasm32")]

mod zip;

use std::cell::RefCell;
use std::path::PathBuf;

use rsqlite_vfs::VfsFilesManager;
use serde::Serialize;
use serde_json::{Value, json};
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil, install};
use tasknotes_client::draft_images::DraftImages;
use tasknotes_client::engine::{Engine, Follow, OFFLINE_GRACE, Outgoing, Then};
use tasknotes_client::wire::{self, RemoteError, Reply, Request};
use tasknotes_core::audit::Interface;
use tasknotes_core::calendar::TimeZone;
use tasknotes_core::device_copy::DeviceCopy;
use tasknotes_core::export::{ExportFormat, suggested_name};
use tasknotes_core::task_images::AddTaskImage;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// The worker hears each of the engine's events, as JSON.
    #[wasm_bindgen(js_namespace = tasknotesHost, js_name = heard)]
    fn heard(event: &str);
}

thread_local! {
    /// The browser's file system, once lent.
    static FILES: RefCell<Option<OpfsSAHPoolUtil>> = const { RefCell::new(None) };
    /// Images of a Task not yet added. The page may close its copy and open
    /// it again meanwhile (the phone's camera hides it), so they wait here.
    static DRAFTS: DraftImages = DraftImages::default();
}

fn error(why: impl std::fmt::Display) -> JsError {
    JsError::new(&why.to_string())
}

fn text(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// Files kept free for the copy being opened: itself, its journal, and what
/// SQLite sets aside while it writes.
const SPARE_FILES: usize = 4;

/// Takes the browser's file system, so copies opened after this are kept;
/// refused where there is none (a private window) or another tab has it.
#[wasm_bindgen]
pub async fn take_files() -> Result<(), JsError> {
    let held = FILES.with(|files| files.borrow_mut().take());
    let files = match held {
        Some(files) => files,
        None => {
            let place = OpfsSAHPoolCfgBuilder::new()
                .directory(".tasknotes")
                .initial_capacity(SPARE_FILES)
                .build();
            install::<WasmOsCallback>(&place, true)
                .await
                .map_err(error)?
        }
    };
    let resumed = async {
        if files.is_paused() {
            files.resume().await?;
        }
        // Every Account that signed in here may have left a copy: there is
        // always room for one more, or it would work from memory.
        files.ensure_capacity(files.len()? + SPARE_FILES).await
    }
    .await
    .map_err(error);
    FILES.with(|kept| *kept.borrow_mut() = Some(files));
    resumed
}

/// Gives the file system back, so another tab can take it. Every copy in it
/// is closed first.
#[wasm_bindgen]
pub fn give_files_back() -> Result<(), JsError> {
    FILES.with(|files| match files.borrow().as_ref() {
        Some(files) => files.pause().map_err(error),
        None => Ok(()),
    })
}

fn place(account: &str) -> PathBuf {
    let safe: String = account
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    PathBuf::from(format!("/{safe}.db"))
}

/// One signed-in Account in this tab.
#[wasm_bindgen]
pub struct Core {
    account: String,
    engine: Engine,
    outgoing: RefCell<Option<Outgoing>>,
}

/// A request for the worker to make: `{method, path, content_type}` and its
/// body.
#[wasm_bindgen]
pub struct Ask {
    request: Request,
}

#[wasm_bindgen]
impl Ask {
    #[wasm_bindgen(getter)]
    pub fn method(&self) -> String {
        self.request.method.to_owned()
    }
    #[wasm_bindgen(getter)]
    pub fn path(&self) -> String {
        self.request.path.clone()
    }
    #[wasm_bindgen(getter)]
    pub fn content_type(&self) -> Option<String> {
        self.request.content_type.clone()
    }
    /// `None` for a request without one.
    #[wasm_bindgen(getter)]
    pub fn body(&self) -> Option<Vec<u8>> {
        (self.request.method != "GET").then(|| self.request.body.clone())
    }
}

/// What the follower does next.
#[wasm_bindgen]
pub struct Next {
    ask: Option<Request>,
    feed: Option<String>,
    then: Option<Then>,
}

#[wasm_bindgen]
impl Next {
    /// A page of rows to read; its answer goes to `rows`.
    pub fn ask(&mut self) -> Option<Ask> {
        self.ask.take().map(|request| Ask { request })
    }
    /// The feed to open, below the Worker's address.
    #[wasm_bindgen(getter)]
    pub fn feed(&self) -> Option<String> {
        self.feed.clone()
    }
    /// Neither: wait, as [`then_text`] says.
    #[wasm_bindgen(getter)]
    pub fn then(&self) -> Option<String> {
        self.then.map(then_text)
    }
}

/// `{"now":true}`, `{"retry":ms}` (a new change ends the wait),
/// `{"pause":ms}` or `{"stop":true}`.
fn then_text(then: Then) -> String {
    let ms = |wait: std::time::Duration| wait.as_millis() as u64;
    match then {
        Then::Now => json!({"now": true}),
        Then::Retry(wait) => json!({"retry": ms(wait)}),
        Then::Pause(wait) => json!({"pause": ms(wait)}),
        Then::Stop => json!({"stop": true}),
    }
    .to_string()
}

fn reply(status: u16, retry_after: Option<u32>, body: Vec<u8>) -> Reply {
    Reply {
        status,
        retry_after: retry_after.map(u64::from),
        body,
    }
}

#[wasm_bindgen]
impl Core {
    /// Opens (or makes) the copy of `account`, named `device` where this
    /// browser's edits are shown. `kept` once `take_files` lent the file
    /// system; without it the copy is in memory.
    #[wasm_bindgen(constructor)]
    pub fn new(account: &str, device: &str, kept: bool) -> Result<Core, JsError> {
        let copy = DeviceCopy::open_as(&place(account), account, Interface::Web).map_err(error)?;
        copy.set_device_name(device).map_err(error)?;
        Ok(Self {
            account: account.to_owned(),
            engine: Engine::new(copy, kept, OFFLINE_GRACE, |event| {
                heard(&event.payload().to_string());
            }),
            outgoing: RefCell::new(None),
        })
    }

    // --- The window -------------------------------------------------------

    /// Runs one of the window's commands; `None` when it is not a shared one.
    pub fn call(&self, command: &str, args: &str) -> Result<Option<String>, JsError> {
        let args: Value = serde_json::from_str(args).map_err(error)?;
        let answer = if command == "create_task" {
            DRAFTS.with(|drafts| tasknotes_client::window::create_task(&self.engine, drafts, &args))
        } else {
            match tasknotes_client::window::call(&self.engine, command, &args) {
                Some(answer) => answer,
                None => return Ok(None),
            }
        };
        Ok(Some(text(&answer.map_err(error)?)))
    }

    /// Keeps an image pasted into the notes of a Task not yet added.
    pub fn stage_image(&self, media_type: String, bytes: Vec<u8>) -> Result<String, JsError> {
        DRAFTS
            .with(|drafts| drafts.stage(media_type, bytes))
            .map_err(error)
    }

    pub fn add_image(
        &self,
        task_id: String,
        media_type: String,
        bytes: Vec<u8>,
    ) -> Result<String, JsError> {
        let input = AddTaskImage {
            task_id,
            media_type,
            bytes,
        };
        let id = uuid::Uuid::new_v4().to_string();
        Ok(text(&self.engine.add_image(&id, input).map_err(error)?))
    }

    /// An image's bytes, or `None`: fetch `image_ask` and `keep_image` them.
    pub fn image(&self, id: &str) -> Result<Option<Vec<u8>>, JsError> {
        Ok(self
            .engine
            .image(id)
            .map_err(error)?
            .map(|(_, bytes)| bytes))
    }

    pub fn image_ask(&self, id: &str) -> Ask {
        Ask {
            request: wire::image(&self.account, id),
        }
    }

    pub fn keep_image(&self, id: &str, status: u16, body: Vec<u8>) -> Result<Vec<u8>, JsError> {
        let bytes = wire::image_bytes(reply(status, None, body)).map_err(error)?;
        self.engine.keep_image(id, &bytes).map_err(error)?;
        Ok(bytes)
    }

    /// The images a Markdown export must fetch first.
    pub fn images_elsewhere(&self) -> Result<Vec<String>, JsError> {
        self.engine.store().images_elsewhere().map_err(error)
    }

    /// `{name}` for an export made now on the clock in `zone`.
    pub fn export_name(&self, markdown: bool, zone: &str) -> String {
        let format = if markdown {
            ExportFormat::Markdown
        } else {
            ExportFormat::Json
        };
        let zone = TimeZone::named(zone).unwrap_or(TimeZone::UTC);
        let name = suggested_name(format, self.engine.copy().now(), zone);
        if markdown {
            format!("{name}.zip")
        } else {
            name
        }
    }

    /// The Markdown export as one ZIP archive.
    pub fn export_markdown(&self, name: &str, private_notes: bool) -> Result<Exported, JsError> {
        let (summary, files) = self
            .engine
            .store()
            .export_markdown_files(private_notes, name)
            .map_err(error)?;
        Ok(Exported {
            summary: text(&summary),
            bytes: zip::archive(&files),
        })
    }

    /// Keeps `zone` as the Account's, for one no device told its own yet:
    /// its calendar days (Daily Snapshots) follow it.
    pub fn tell_time_zone(&self, zone: &str) -> Result<(), JsError> {
        let settings = self.engine.store().account_settings().map_err(error)?;
        let args = json!({"timeZone": zone, "expectedRevision": settings.revision});
        self.engine.change("set_time_zone", args).map_err(error)?;
        Ok(())
    }

    pub fn status(&self) -> String {
        text(&self.engine.status())
    }

    /// Tells the status when it changed: call it about each second while
    /// the connection is lost, since the grace passes on its own.
    pub fn publish_status(&self) {
        self.engine.publish_status();
    }

    // --- Sending ----------------------------------------------------------

    /// The next Pending Change to send, or `None` when nothing waits.
    pub fn outgoing(&self) -> Result<Option<Ask>, JsError> {
        let Some(outgoing) = self.engine.outgoing() else {
            return Ok(None);
        };
        let request =
            wire::send(&self.account, &outgoing.change, outgoing.body.clone()).map_err(error)?;
        *self.outgoing.borrow_mut() = Some(outgoing);
        Ok(Some(Ask { request }))
    }

    /// The answer to `outgoing`.
    pub fn sent(&self, status: u16, retry_after: Option<u32>, body: Vec<u8>) -> String {
        self.settle(wire::outcome(&reply(status, retry_after, body)))
    }

    /// `outgoing` never got its answer.
    pub fn not_sent(&self, why: &str) -> String {
        self.settle(Err(RemoteError::Unreachable(why.to_owned())))
    }

    fn settle(&self, answer: Result<tasknotes_core::commands::Outcome, RemoteError>) -> String {
        let outgoing = self.outgoing.borrow_mut().take();
        then_text(outgoing.map_or(Then::Now, |outgoing| self.engine.sent(&outgoing, answer)))
    }

    // --- Following --------------------------------------------------------

    /// What to read next: a page of rows, or the feed.
    pub fn follow(&self) -> Next {
        let (ask, feed, then) = match self.engine.follow() {
            Ok(Follow::Rows {
                table,
                after,
                limit,
            }) => (
                Some(wire::rows(&self.account, table, after.as_ref(), limit)),
                None,
                None,
            ),
            Ok(Follow::Feed { after }) => (None, Some(wire::feed(&self.account, after)), None),
            Err(error) => (None, None, Some(self.engine.ended(Err(error)))),
        };
        Next { ask, feed, then }
    }

    /// The page `follow` asked for: when to follow on.
    pub fn rows(&self, status: u16, retry_after: Option<u32>, body: Vec<u8>) -> String {
        let read = wire::rows_page(&reply(status, retry_after, body))
            .and_then(|page| self.engine.rows(&page));
        then_text(match read {
            Ok(()) => Then::Now,
            Err(error) => self.engine.ended(Err(error)),
        })
    }

    /// The feed is open.
    pub fn following(&self) {
        self.engine.following();
    }

    /// One message of the feed: `None` to keep reading, or this feed is
    /// over and when to follow anew.
    pub fn heard(&self, message: &str) -> Option<String> {
        match wire::feed_message(message).and_then(|message| self.engine.heard(message)) {
            Ok(true) => None,
            Ok(false) => Some(then_text(self.engine.ended(Ok(())))),
            Err(error) => Some(then_text(self.engine.ended(Err(error)))),
        }
    }

    /// The feed closed, or could not be opened, or a page never came.
    /// `status` is what the Account answers a plain request now, since a
    /// browser does not say why a WebSocket failed.
    pub fn ended(&self, status: Option<u16>, retry_after: Option<u32>, body: Vec<u8>) -> String {
        let why = match status {
            Some(status) if status != 200 => wire::failure(&reply(status, retry_after, body)),
            _ => RemoteError::Unreachable("the feed closed".into()),
        };
        then_text(self.engine.ended(Err(why)))
    }

    // --- The end ----------------------------------------------------------

    /// Closes the copy. Without its changes still waiting it can also be
    /// removed (signing out); with them it stays, and they are sent once
    /// this browser signs in to the Account again (ADR 0021).
    pub fn close(self, remove: bool) -> Result<(), JsError> {
        self.engine.stop();
        let waiting = !self
            .engine
            .copy()
            .pending()
            .map(|pending| pending.is_empty())
            .unwrap_or(false);
        let path = place(&self.account);
        drop(self);
        tasknotes_core::db::Database::at(&path).close();
        if remove && !waiting {
            DRAFTS.with(DraftImages::clear);
            FILES.with(|files| match files.borrow().as_ref() {
                Some(files) => files
                    .remove(&path.to_string_lossy())
                    .map(|_| ())
                    .map_err(error),
                None => Ok(()),
            })?;
        }
        Ok(())
    }
}

/// An export ready to be saved.
#[wasm_bindgen]
pub struct Exported {
    summary: String,
    bytes: Vec<u8>,
}

#[wasm_bindgen]
impl Exported {
    #[wasm_bindgen(getter)]
    pub fn summary(&self) -> String {
        self.summary.clone()
    }
    pub fn bytes(self) -> Vec<u8> {
        self.bytes
    }
}
