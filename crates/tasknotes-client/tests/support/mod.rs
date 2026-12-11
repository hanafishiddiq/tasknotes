//! An Account in-process: the core itself on a file, answering as the
//! Worker does, with a switch that cuts the network. Synthetic data only.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tasknotes_client::remote::{Feed, FeedMessage, Remote, RemoteError};
use tasknotes_core::audit::Interface;
use tasknotes_core::commands::{FeedRead, Outcome, Refusal, RowsPage};
use tasknotes_core::device_copy::PendingChange;
use tasknotes_core::task_images::StoredImage;
use tasknotes_core::tasks::{TaskError, TaskStore};

pub const ACCOUNT: &str = "acct-synthetic-1";

/// What the network does now.
#[derive(Clone, Default)]
pub struct Network {
    down: Arc<AtomicBool>,
    signed_out: Arc<AtomicBool>,
    /// Every request that reached the Account.
    pub calls: Arc<AtomicUsize>,
}

impl Network {
    pub fn cut(&self) {
        self.down.store(true, Ordering::SeqCst);
    }
    pub fn restore(&self) {
        self.down.store(false, Ordering::SeqCst);
    }
    pub fn end_session(&self) {
        self.signed_out.store(true, Ordering::SeqCst);
    }
    fn check(&self) -> Result<(), RemoteError> {
        if self.signed_out.load(Ordering::SeqCst) {
            return Err(RemoteError::SignedOut);
        }
        if self.down.load(Ordering::SeqCst) {
            return Err(RemoteError::Unreachable("the network is cut".into()));
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

pub struct LocalRemote {
    pub account: TaskStore,
    pub network: Network,
    /// The image bytes uploaded, as the Account keeps them apart.
    pub images: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    /// The Account's clock, when a test fakes it; the real one otherwise.
    account_now: Mutex<Option<i64>>,
}

impl LocalRemote {
    pub fn new(account: TaskStore, network: Network) -> Self {
        Self {
            account,
            network,
            images: Arc::default(),
            account_now: Mutex::new(None),
        }
    }

    /// Keeps uploaded bytes in `images`, which outlives this remote.
    pub fn sharing_images(mut self, images: Arc<Mutex<HashMap<String, Vec<u8>>>>) -> Self {
        self.images = images;
        self
    }

    /// Fakes the Account's clock from now on.
    pub fn set_account_time(&self, now: i64) {
        *self.account_now.lock().unwrap() = Some(now);
    }
}

fn refused(error: TaskError) -> RemoteError {
    match error {
        TaskError::DatabaseRestored => RemoteError::Restored,
        other => RemoteError::Refused(Refusal {
            code: other.code().into(),
            message: other.to_string(),
        }),
    }
}

impl Remote for LocalRemote {
    fn send(&self, change: &PendingChange, body: Option<Vec<u8>>) -> Result<Outcome, RemoteError> {
        self.network.check()?;
        if change.is_image() {
            let bytes = body.unwrap_or_default();
            let args = &change.args;
            let image = StoredImage::of(
                args["id"].as_str().unwrap_or_default(),
                args["taskId"].as_str().unwrap_or_default(),
                args["mediaType"].as_str().unwrap_or_default(),
                &bytes,
            )
            .map_err(refused)?;
            self.images.lock().unwrap().insert(image.id.clone(), bytes);
            return self
                .account
                .run_stored_image(image, change.read_revision, change.client_change_id.clone())
                .map_err(refused);
        }
        match *self.account_now.lock().unwrap() {
            Some(now) => self.account.run_command_at(change.envelope(), now),
            None => self.account.run_command(change.envelope()),
        }
        .map_err(refused)
    }

    fn rows(
        &self,
        table: &str,
        after: Option<&Value>,
        limit: u32,
    ) -> Result<RowsPage, RemoteError> {
        self.network.check()?;
        self.account.rows_page(table, after, limit).map_err(refused)
    }

    fn follow(&self, after: i64) -> Result<Box<dyn Feed>, RemoteError> {
        self.network.check()?;
        Ok(Box::new(LocalFeed {
            account: self.account.clone(),
            network: self.network.clone(),
            after,
            queue: Vec::new(),
        }))
    }

    fn image(&self, id: &str) -> Result<Vec<u8>, RemoteError> {
        self.network.check()?;
        self.images
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or(RemoteError::Refused(Refusal {
                code: "not_found".into(),
                message: "No such image".into(),
            }))
    }
}

struct LocalFeed {
    account: TaskStore,
    network: Network,
    after: i64,
    queue: Vec<FeedMessage>,
}

impl Feed for LocalFeed {
    fn next(&mut self) -> Result<FeedMessage, RemoteError> {
        if self.network.down.load(Ordering::SeqCst)
            || self.network.signed_out.load(Ordering::SeqCst)
        {
            return Err(RemoteError::Unreachable("the feed closed".into()));
        }
        if !self.queue.is_empty() {
            return Ok(self.queue.remove(0));
        }
        match self.account.feed_after(self.after, 500).map_err(refused)? {
            FeedRead::Resync { last_seq, restored } => {
                Ok(FeedMessage::Resync { last_seq, restored })
            }
            FeedRead::Entries { entries, last_seq } => {
                if entries.is_empty() {
                    std::thread::sleep(Duration::from_millis(10));
                    return Ok(FeedMessage::Idle);
                }
                self.after = entries.last().unwrap().seq;
                self.queue = entries.into_iter().map(FeedMessage::Entry).collect();
                self.queue.push(FeedMessage::CaughtUp(last_seq));
                Ok(self.queue.remove(0))
            }
        }
    }
}

/// A Remote that fails the test if anything reaches the network.
pub struct NoNetwork;

impl Remote for NoNetwork {
    fn send(&self, _: &PendingChange, _: Option<Vec<u8>>) -> Result<Outcome, RemoteError> {
        panic!("a change went to the network on the path of a click")
    }
    fn rows(&self, _: &str, _: Option<&Value>, _: u32) -> Result<RowsPage, RemoteError> {
        panic!("rows were read from the network on the path of a click")
    }
    fn follow(&self, _: i64) -> Result<Box<dyn Feed>, RemoteError> {
        panic!("the feed was opened on the path of a click")
    }
    fn image(&self, _: &str) -> Result<Vec<u8>, RemoteError> {
        panic!("an image was fetched on the path of a click")
    }
}

/// An Account on a file, acting as the Mac's commands reach it.
pub fn account(path: &std::path::Path) -> TaskStore {
    TaskStore::open_as(path, Interface::Desktop)
        .unwrap()
        .acting_account(ACCOUNT)
        .unwrap()
}

/// Another client of the same Account (the website).
pub fn other_client(path: &std::path::Path) -> TaskStore {
    TaskStore::open_as(path, Interface::Web)
        .unwrap()
        .acting_account(ACCOUNT)
        .unwrap()
}

/// Waits up to `limit` for `ready`.
pub fn eventually(limit: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let until = std::time::Instant::now() + limit;
    while std::time::Instant::now() < until {
        if ready() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    ready()
}
