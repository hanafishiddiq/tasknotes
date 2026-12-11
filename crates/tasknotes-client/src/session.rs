//! A signed-in desktop (ADR 0016): the Device Copy every screen reads, and
//! two threads that keep it in step with the Account.
//! - **The sender** sends Pending Changes in order, one after the other's
//!   answer, and hands each answer to the copy.
//! - **The follower** keeps the change feed open from the copy's last
//!   sequence and applies each entry; it builds the copy from the
//!   Account's rows first, and again after a `resync`.
//!
//! A connection lost for less than the grace (about 30 seconds) changes
//! nothing on screen: changes wait as Pending Changes. Past it the Mac is
//! Offline, and still takes every change but a Bulk Change decision (ADR
//! 0021): each waits as a Pending Change, carrying when it was made by the
//! Account's clock, measured from each answer. Back online, the sender
//! sends what waited, oldest first, and the Account decides each field an
//! edit elsewhere met by the clock. A rebuild (a long absence, a Restore)
//! keeps every Pending Change.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tasknotes_core::commands::{Refusal, fed_tables};
use tasknotes_core::device_copy::{Answered, Applied, DeviceCopy, OutsideChanges};
use tasknotes_core::overwritten::Notice;
use tasknotes_core::task_images::{AddTaskImage, TaskImage};
use tasknotes_core::tasks::{TaskError, TaskStore};

use crate::remote::{FeedMessage, Remote, RemoteError};

/// How long a lost connection stays invisible (ADR 0016).
pub const OFFLINE_GRACE: Duration = Duration::from_secs(30);
/// Rows read in one page while building the copy.
const ROWS_PAGE: u32 = 500;
/// The longest wait between two tries to reach the Account.
const RETRY_MAX: Duration = Duration::from_secs(10);

/// What kind of change the person makes. Every kind is taken Offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Edit,
    QuickCapture,
    PomodoroSession,
}

/// The commands that decide a Bulk Change: only online, so a stale preview
/// is never applied (ADR 0021).
pub const ONLINE_ONLY: &[&str] = &["approve_bulk_request", "decline_bulk_request"];

/// Why a change was not made.
#[derive(Debug)]
pub enum ChangeError {
    /// A Bulk Change decision, Offline.
    Offline,
    /// The copy is still being built from the Account.
    Loading,
    Core(TaskError),
}

impl std::fmt::Display for ChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline => f.write_str(OFFLINE_REASON),
            Self::Loading => {
                f.write_str("Tasknotes is still loading your Account; try again in a moment")
            }
            Self::Core(error) => write!(f, "{error}"),
        }
    }
}

/// What the window says about a Bulk Change decision while Offline.
pub const OFFLINE_REASON: &str =
    "Approve and Decline need Tasknotes online, so a Bulk Change is decided on its latest preview";

impl From<TaskError> for ChangeError {
    fn from(error: TaskError) -> Self {
        Self::Core(error)
    }
}

/// What the window shows of the connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Past the grace: the "Offline — your changes are sent when you're
    /// back" banner.
    pub offline: bool,
    /// The copy is being built from the Account.
    pub loading: bool,
    /// Pending Changes not yet confirmed.
    pub pending: usize,
}

/// What the session tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Status(Status),
    /// Feed entries were applied; the window reads again.
    Applied(Applied),
    /// A change was refused and taken out of the copy.
    Refused {
        command: String,
        args: Value,
        refusal: Refusal,
    },
    /// Edits of this Mac's that lost to a later edit made elsewhere, kept
    /// as Overwritten Versions: told once (ADR 0021).
    Overwritten(usize),
    /// A change of this Mac's went into an item Removed elsewhere, or took a
    /// numbered name: told once.
    Notice(Notice),
    /// The copy was built anew; every window reads everything again.
    Rebuilt,
    /// The device session ended; the app asks to sign in again.
    SignedOut,
}

type Listener = Box<dyn Fn(Event) + Send + Sync>;

struct Shared {
    copy: DeviceCopy,
    remote: Box<dyn Remote>,
    listener: Listener,
    grace: Duration,
    connection: Mutex<Connection>,
    /// Woken when a change waits to be sent.
    wake: (Mutex<bool>, Condvar),
    rebuild: AtomicBool,
    /// The rebuild asked for is because of a Restore.
    restored: AtomicBool,
    stop: AtomicBool,
    last_status: Mutex<Option<Status>>,
}

#[derive(Default)]
struct Connection {
    /// When the connection was lost, if it is.
    lost_since: Option<Instant>,
    /// The follower's feed is open.
    following: bool,
}

/// One signed-in Account on this Mac.
pub struct Session {
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Session {
    /// The session over `copy`, reaching the Account through `remote`;
    /// `listener` hears every [`Event`]. Nothing is sent until `start`.
    pub fn new(
        copy: DeviceCopy,
        remote: Box<dyn Remote>,
        grace: Duration,
        listener: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                copy,
                remote,
                listener: Box::new(listener),
                grace,
                connection: Mutex::new(Connection {
                    lost_since: Some(Instant::now()),
                    following: false,
                }),
                wake: (Mutex::new(false), Condvar::new()),
                rebuild: AtomicBool::new(false),
                restored: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                last_status: Mutex::new(None),
            }),
            threads: Vec::new(),
        }
    }

    /// Starts the sender and the follower.
    pub fn start(&mut self) {
        let sender = Arc::clone(&self.shared);
        let follower = Arc::clone(&self.shared);
        self.threads.push(
            std::thread::Builder::new()
                .name("tasknotes-sender".into())
                .spawn(move || sender.send_loop())
                .expect("the sender thread"),
        );
        self.threads.push(
            std::thread::Builder::new()
                .name("tasknotes-follower".into())
                .spawn(move || follower.follow_loop())
                .expect("the follower thread"),
        );
    }

    /// The copy every read goes to: no network on the path of a click.
    pub fn store(&self) -> &TaskStore {
        self.shared.copy.store()
    }

    pub fn copy(&self) -> &DeviceCopy {
        &self.shared.copy
    }

    /// Makes a change at once on the copy and sends it.
    pub fn change(
        &self,
        kind: ChangeKind,
        command: &str,
        args: Value,
    ) -> Result<Value, ChangeError> {
        self.admit(kind, command)?;
        let local = self.shared.copy.apply_local(command, args)?;
        self.shared.wake_sender();
        self.shared.publish_status();
        Ok(local.answer?)
    }

    /// Adds an image under `id`, kept on the copy and uploaded.
    pub fn add_image(&self, id: &str, input: AddTaskImage) -> Result<Value, ChangeError> {
        self.admit(ChangeKind::Edit, "add_task_image")?;
        let local = self.shared.copy.apply_local_image(id, input)?;
        self.shared.wake_sender();
        self.shared.publish_status();
        Ok(local.answer?)
    }

    fn admit(&self, _kind: ChangeKind, command: &str) -> Result<(), ChangeError> {
        let status = self.shared.status();
        if status.loading {
            return Err(ChangeError::Loading);
        }
        if status.offline && ONLINE_ONLY.contains(&command) {
            return Err(ChangeError::Offline);
        }
        Ok(())
    }

    /// An image and its bytes; bytes the copy has only described are
    /// fetched once and kept, so the notes open without waiting next time.
    pub fn read_image(&self, id: &str) -> Result<(TaskImage, Vec<u8>), ChangeError> {
        match self.store().read_task_image(id) {
            Err(TaskError::TaskImageElsewhere) => {
                let bytes = self
                    .shared
                    .remote
                    .image(id)
                    .map_err(|_| ChangeError::Core(TaskError::TaskImageElsewhere))?;
                let image = self.shared.copy.keep_image_bytes(id, &bytes)?;
                Ok((image, bytes))
            }
            other => Ok(other?),
        }
    }

    pub fn status(&self) -> Status {
        self.shared.status()
    }

    pub fn outside_changes(&self, seen: Option<i64>) -> Result<OutsideChanges, TaskError> {
        self.shared.copy.outside_changes(seen)
    }

    /// Stops both threads and waits for them.
    pub fn close(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake_sender();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shut();
    }
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn emit(&self, event: Event) {
        (self.listener)(event);
    }

    fn status(&self) -> Status {
        let connection = self.connection.lock().unwrap_or_else(|p| p.into_inner());
        let offline = connection
            .lost_since
            .is_some_and(|since| since.elapsed() >= self.grace);
        Status {
            offline,
            loading: !self.copy.is_loaded().unwrap_or(false),
            pending: self.copy.pending().map(|p| p.len()).unwrap_or(0),
        }
    }

    /// Tells the app the status when it changed.
    fn publish_status(&self) {
        let status = self.status();
        let mut last = self.last_status.lock().unwrap_or_else(|p| p.into_inner());
        if *last != Some(status) {
            *last = Some(status);
            drop(last);
            self.emit(Event::Status(status));
        }
    }

    fn reached(&self) {
        let mut connection = self.connection.lock().unwrap_or_else(|p| p.into_inner());
        if connection.following {
            connection.lost_since = None;
        }
    }

    fn lost(&self) {
        let mut connection = self.connection.lock().unwrap_or_else(|p| p.into_inner());
        connection.lost_since.get_or_insert_with(Instant::now);
    }

    fn set_following(&self, following: bool) {
        let mut connection = self.connection.lock().unwrap_or_else(|p| p.into_inner());
        connection.following = following;
        if following {
            connection.lost_since = None;
        } else {
            connection.lost_since.get_or_insert_with(Instant::now);
        }
    }

    fn wake_sender(&self) {
        let (flag, condvar) = &self.wake;
        *flag.lock().unwrap_or_else(|p| p.into_inner()) = true;
        condvar.notify_all();
    }

    /// Waits up to `timeout` for a wake; true when woken.
    fn wait_for_wake(&self, timeout: Duration) -> bool {
        let (flag, condvar) = &self.wake;
        let guard = flag.lock().unwrap_or_else(|p| p.into_inner());
        let (mut guard, _) = condvar
            .wait_timeout_while(guard, timeout, |woken| !*woken && !self.stopped())
            .unwrap_or_else(|p| p.into_inner());
        std::mem::replace(&mut *guard, false)
    }

    /// Sleeps up to `pause`, waking early to stop.
    fn pause(&self, pause: Duration) {
        let until = Instant::now() + pause;
        while !self.stopped() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50).min(until - Instant::now()));
            self.publish_status();
        }
    }

    fn signed_out(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.wake_sender();
        self.emit(Event::SignedOut);
    }

    // --- The sender -------------------------------------------------------

    fn send_loop(&self) {
        let mut retry = Duration::from_millis(500);
        while !self.stopped() {
            match self.send_waiting() {
                Ok(()) => {
                    retry = Duration::from_millis(500);
                    self.wait_for_wake(Duration::from_secs(5));
                }
                Err(RemoteError::SignedOut) => return self.signed_out(),
                Err(RemoteError::RateLimited(wait)) => self.pause(wait),
                Err(_) => {
                    self.lost();
                    self.publish_status();
                    // Woken early by a new change, it tries again at once.
                    self.wait_for_wake(retry);
                    retry = (retry * 2).min(RETRY_MAX);
                }
            }
            self.publish_status();
        }
    }

    /// Sends every unanswered change, in order, until none is left.
    fn send_waiting(&self) -> Result<(), RemoteError> {
        loop {
            if self.stopped() || !self.copy.is_loaded().unwrap_or(false) {
                return Ok(());
            }
            let waiting = self
                .copy
                .unanswered()
                .map_err(|e| RemoteError::Unreachable(e.to_string()))?;
            let Some(change) = waiting.into_iter().next() else {
                return Ok(());
            };
            let body = if change.is_image() {
                self.copy.image_bytes(&change.client_change_id).ok()
            } else {
                None
            };
            let sent_at = self.copy.now();
            let answered = match self.remote.send(&change, body) {
                Ok(outcome) => {
                    self.reached();
                    self.measure(sent_at, outcome.now);
                    self.tell(&outcome.notices);
                    self.copy.answered(&outcome)
                }
                Err(RemoteError::Refused(refusal)) => {
                    self.reached();
                    self.copy.refused(&change.client_change_id, refusal)
                }
                Err(RemoteError::Restored) => {
                    self.restored.store(true, Ordering::SeqCst);
                    self.rebuild.store(true, Ordering::SeqCst);
                    return Ok(());
                }
                Err(other) => return Err(other),
            };
            match answered {
                Ok(Answered::Kept) => {}
                // A refusal still writes its Audit Entry, so the feed may
                // have settled the change before this answer came: the copy
                // no longer has it, the change sent here does.
                Ok(Answered::Refused { refusal, .. }) => self.emit(Event::Refused {
                    command: change.command.clone(),
                    args: change.args.clone(),
                    refusal,
                }),
                Err(error) => return Err(RemoteError::Unreachable(error.to_string())),
            }
            self.publish_status();
        }
    }

    /// Keeps the Account's clock against this Mac's, measured from one
    /// answer: half the round trip is taken as the way back.
    fn measure(&self, sent_at: i64, account_now: Option<i64>) {
        let Some(account_now) = account_now else {
            return;
        };
        let received_at = self.copy.now();
        let midway = sent_at + (received_at - sent_at) / 2;
        let _ = self.copy.set_clock_offset(account_now - midway);
    }

    /// Tells the window once what a change of this Mac's left.
    fn tell(&self, notices: &[Notice]) {
        let lost = notices
            .iter()
            .filter(|n| matches!(n, Notice::Overwritten { .. }))
            .count();
        if lost > 0 {
            self.emit(Event::Overwritten(lost));
        }
        for notice in notices {
            if !matches!(notice, Notice::Overwritten { .. }) {
                self.emit(Event::Notice(notice.clone()));
            }
        }
    }

    // --- The follower -----------------------------------------------------

    fn follow_loop(&self) {
        let mut retry = Duration::from_millis(500);
        while !self.stopped() {
            let result = self.follow_once();
            self.set_following(false);
            match result {
                Ok(()) => retry = Duration::from_millis(500),
                Err(RemoteError::SignedOut) => return self.signed_out(),
                Err(RemoteError::RateLimited(wait)) => self.pause(wait),
                Err(_) => {
                    self.publish_status();
                    self.pause(retry);
                    retry = (retry * 2).min(RETRY_MAX);
                }
            }
        }
    }

    /// Builds the copy if it must be, then follows the feed until the
    /// socket ends, a resync is asked for, or the session stops.
    fn follow_once(&self) -> Result<(), RemoteError> {
        let unloaded = !self.copy.is_loaded().map_err(core)?;
        if unloaded || self.rebuild.swap(false, Ordering::SeqCst) {
            self.rebuild_copy()?;
        }
        let mut feed = self.remote.follow(self.copy.last_seq().map_err(core)?)?;
        self.set_following(true);
        self.publish_status();
        // A change waiting since before the connection came back goes now.
        self.wake_sender();
        let mut batch = Vec::new();
        while !self.stopped() {
            match feed.next()? {
                FeedMessage::Entry(entry) => {
                    batch.push(entry);
                    // Apply at once while live; in larger steps while
                    // catching up, so a long absence is one quick redraw.
                    if batch.len() >= 200 {
                        self.apply(&mut batch)?;
                    }
                }
                FeedMessage::CaughtUp(_) | FeedMessage::Idle => {
                    self.apply(&mut batch)?;
                    self.publish_status();
                    if self.rebuild.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                }
                FeedMessage::Resync { restored, .. } => {
                    self.apply(&mut batch)?;
                    if restored {
                        self.restored.store(true, Ordering::SeqCst);
                    }
                    self.rebuild.store(true, Ordering::SeqCst);
                    return Ok(());
                }
            }
            if !batch.is_empty() && batch.len() < 200 {
                self.apply(&mut batch)?;
            }
        }
        Ok(())
    }

    fn apply(
        &self,
        batch: &mut Vec<tasknotes_core::commands::FeedEntry>,
    ) -> Result<(), RemoteError> {
        if batch.is_empty() {
            return Ok(());
        }
        let applied = self.copy.apply_feed(batch).map_err(core)?;
        batch.clear();
        if applied.overwritten > 0 {
            self.emit(Event::Overwritten(applied.overwritten));
        }
        self.emit(Event::Applied(applied));
        self.publish_status();
        Ok(())
    }

    /// Builds the copy anew from the Account's rows, page by page, then
    /// replays the Pending Changes on top; after a Restore they are kept as
    /// Overwritten Versions instead.
    fn rebuild_copy(&self) -> Result<(), RemoteError> {
        self.publish_status();
        let restored = self.restored.swap(false, Ordering::SeqCst);
        self.copy.begin_rebuild(restored).map_err(core)?;
        self.publish_status();
        let mut first = None;
        for table in fed_tables() {
            let mut after: Option<Value> = None;
            loop {
                if self.stopped() {
                    return Ok(());
                }
                let page = self.remote.rows(table, after.as_ref(), ROWS_PAGE)?;
                first.get_or_insert(page.last_seq);
                self.copy.load_rows(&page).map_err(core)?;
                match page.next_after {
                    Some(next) => after = Some(next),
                    None => break,
                }
            }
        }
        self.copy.finish_rebuild(first.unwrap_or(0)).map_err(core)?;
        self.emit(Event::Rebuilt);
        self.publish_status();
        Ok(())
    }
}

fn core(error: TaskError) -> RemoteError {
    RemoteError::Unreachable(error.to_string())
}
