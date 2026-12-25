//! A signed-in device (ADR 0016): the rules that keep its Device Copy in
//! step with the Account, with no thread and no network of their own. A
//! driver does two jobs with it, each one step at a time:
//! - **Sending**: [`Engine::outgoing`] names the next Pending Change, the
//!   driver sends it, and [`Engine::sent`] takes the answer.
//! - **Following**: [`Engine::follow`] names what to read next: a page of
//!   the Account's rows while the copy is being built, then the change
//!   feed, whose messages go to [`Engine::heard`].
//!
//! The Mac's driver is two threads ([`crate::session`]); the website's is
//! its Web Worker. Both say what they saw, and [`Then`] says when to go on.
//!
//! A connection lost for less than the grace (about 30 seconds) changes
//! nothing on screen: changes wait as Pending Changes. Past it the device is
//! Offline, and still takes every change but a Bulk Change decision (ADR
//! 0021): each waits as a Pending Change, carrying when it was made by the
//! Account's clock, measured from each answer. Back online, what waited is
//! sent oldest first, and the Account decides each field an edit elsewhere
//! met by the clock. A rebuild (a long absence, a Restore) keeps every
//! Pending Change. A copy that goes with the page that made it (a browser
//! without a file system of its own) takes no change while Offline.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tasknotes_core::commands::{Outcome, Refusal, RowsPage, fed_tables};
use tasknotes_core::device_copy::{Answered, Applied, DeviceCopy, OutsideChanges, PendingChange};
use tasknotes_core::overwritten::Notice;
use tasknotes_core::task_images::{AddTaskImage, TaskImage};
use tasknotes_core::tasks::{TaskError, TaskStore};
use web_time::Instant;

use crate::wire::{FeedMessage, RemoteError};

/// How long a lost connection stays invisible (ADR 0016).
pub const OFFLINE_GRACE: Duration = Duration::from_secs(30);
/// How long a driver with nothing to send waits before it looks again.
pub const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// Rows read in one page while building the copy.
const ROWS_PAGE: u32 = 500;
/// The first and the longest wait between two tries to reach the Account.
const RETRY_MIN: Duration = Duration::from_millis(500);
const RETRY_MAX: Duration = Duration::from_secs(10);
/// Feed entries applied in one step while catching up, so a long absence is
/// one quick redraw.
const CATCH_UP: usize = 200;

/// The commands that decide a Bulk Change: only online, so a stale preview
/// is never applied (ADR 0021).
pub const ONLINE_ONLY: &[&str] = &["approve_bulk_request", "decline_bulk_request"];

/// Why a change was not made.
#[derive(Debug)]
pub enum ChangeError {
    /// A Bulk Change decision, Offline.
    Offline,
    /// Any change, Offline, on a copy that goes with its page.
    ReadOnly,
    /// The copy is still being built from the Account.
    Loading,
    Core(TaskError),
}

impl std::fmt::Display for ChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline => f.write_str(OFFLINE_REASON),
            Self::ReadOnly => f.write_str(READ_ONLY_REASON),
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
/// What it says about any change while Offline on a copy that is not kept.
pub const READ_ONLY_REASON: &str = "You are offline and this browser cannot keep changes, so nothing can be changed until you are back";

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
    /// The copy outlives its page: false only in a browser that has no file
    /// system to keep it in, where Offline is read-only.
    pub kept: bool,
}

/// What the engine tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Status(Status),
    /// Feed entries were applied; the window reads again.
    Applied(Applied),
    /// More of the Account arrived while the copy is being built; the
    /// window may show what is there. The table it was.
    Filling(&'static str),
    /// A change was refused and taken out of the copy.
    Refused {
        command: String,
        args: Value,
        refusal: Refusal,
    },
    /// Edits of this device's that lost to a later edit made elsewhere, kept
    /// as Overwritten Versions: told once (ADR 0021).
    Overwritten(usize),
    /// A change of this device's went into an item Removed elsewhere, or
    /// took a numbered name: told once.
    Notice(Notice),
    /// The copy was built anew; every window reads everything again.
    Rebuilt,
    /// The device session ended; the app asks to sign in again.
    SignedOut,
}

impl Event {
    /// The event as the window hears it.
    pub fn payload(&self) -> Value {
        use serde_json::json;
        match self {
            Self::Status(status) => json!({"kind": "status", "status": status}),
            Self::Applied(applied) => json!({"kind": "applied", "outside": applied.outside}),
            Self::Filling(table) => json!({"kind": "filling", "table": table}),
            Self::Refused {
                command, refusal, ..
            } => {
                json!({"kind": "refused", "command": command, "code": refusal.code, "message": refusal.message})
            }
            Self::Overwritten(count) => json!({"kind": "overwritten", "count": count}),
            Self::Notice(notice) => json!({"kind": "notice", "notice": notice}),
            Self::Rebuilt => json!({"kind": "rebuilt"}),
            Self::SignedOut => json!({"kind": "signedOut"}),
        }
    }
}

/// When a driver goes on with a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    Now,
    /// After this long, or at once when a new change waits to be sent.
    Retry(Duration),
    /// After this long, whatever comes.
    Pause(Duration),
    /// The session ended: the job is over.
    Stop,
}

/// A Pending Change to send now.
#[derive(Debug, Clone)]
pub struct Outgoing {
    pub change: PendingChange,
    /// An image's bytes.
    pub body: Option<Vec<u8>>,
    /// The device's clock as it was sent.
    pub sent_at: i64,
}

/// What the follower reads next.
#[derive(Debug, Clone, PartialEq)]
pub enum Follow {
    /// One page of rows, for a copy being built; its answer goes to
    /// [`Engine::rows`].
    Rows {
        table: &'static str,
        after: Option<Value>,
        limit: u32,
    },
    /// The feed after this sequence; call [`Engine::following`] once open.
    Feed { after: i64 },
}

type Listener = Box<dyn Fn(Event) + Send + Sync>;

/// One signed-in Account on this device.
pub struct Engine {
    copy: DeviceCopy,
    /// The copy outlives the page or process that made it.
    kept: bool,
    listener: Listener,
    grace: Duration,
    connection: Mutex<Connection>,
    send_retry: Mutex<Backoff>,
    follow_state: Mutex<Following>,
    rebuild: AtomicBool,
    /// The rebuild asked for is because of a Restore.
    restored: AtomicBool,
    stop: AtomicBool,
    last_status: Mutex<Option<Status>>,
}

struct Connection {
    /// When the connection was lost, if it is.
    lost_since: Option<Instant>,
    /// The follower's feed is open.
    following: bool,
}

struct Backoff(Duration);

impl Backoff {
    fn next(&mut self) -> Duration {
        let wait = self.0;
        self.0 = (wait * 2).min(RETRY_MAX);
        wait
    }

    fn reset(&mut self) {
        self.0 = RETRY_MIN;
    }
}

struct Following {
    retry: Backoff,
    /// How far the copy being built is.
    building: Option<Building>,
    /// Everything sent before the feed opened has arrived.
    live: bool,
    batch: Vec<tasknotes_core::commands::FeedEntry>,
}

struct Building {
    tables: Vec<&'static str>,
    table: usize,
    after: Option<Value>,
    /// The feed sequence of the first page: the feed is followed from here.
    first: Option<i64>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn core(error: TaskError) -> RemoteError {
    RemoteError::Unreachable(error.to_string())
}

impl Engine {
    /// The engine over `copy`, which outlives its page when `kept`;
    /// `listener` hears every [`Event`].
    pub fn new(
        copy: DeviceCopy,
        kept: bool,
        grace: Duration,
        listener: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        Self {
            copy,
            kept,
            listener: Box::new(listener),
            grace,
            connection: Mutex::new(Connection {
                lost_since: Some(Instant::now()),
                following: false,
            }),
            send_retry: Mutex::new(Backoff(RETRY_MIN)),
            follow_state: Mutex::new(Following {
                retry: Backoff(RETRY_MIN),
                building: None,
                live: false,
                batch: Vec::new(),
            }),
            rebuild: AtomicBool::new(false),
            restored: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            last_status: Mutex::new(None),
        }
    }

    // --- The window -------------------------------------------------------

    /// The copy every read goes to: no network on the path of a click.
    pub fn store(&self) -> &TaskStore {
        self.copy.store()
    }

    pub fn copy(&self) -> &DeviceCopy {
        &self.copy
    }

    /// Makes a change at once on the copy; the driver sends it next.
    pub fn change(&self, command: &str, args: Value) -> Result<Value, ChangeError> {
        self.admit(command)?;
        let local = self.copy.apply_local(command, args)?;
        self.publish_status();
        Ok(local.answer?)
    }

    /// Adds an image under `id`, kept on the copy and uploaded.
    pub fn add_image(&self, id: &str, input: AddTaskImage) -> Result<Value, ChangeError> {
        self.admit("add_task_image")?;
        let local = self.copy.apply_local_image(id, input)?;
        self.publish_status();
        Ok(local.answer?)
    }

    fn admit(&self, command: &str) -> Result<(), ChangeError> {
        let status = self.status();
        if status.loading {
            return Err(ChangeError::Loading);
        }
        if status.offline && !self.kept {
            return Err(ChangeError::ReadOnly);
        }
        if status.offline && ONLINE_ONLY.contains(&command) {
            return Err(ChangeError::Offline);
        }
        Ok(())
    }

    /// An image and its bytes, or `None` when the copy has only described
    /// it: fetch the bytes and hand them to [`Engine::keep_image`].
    pub fn image(&self, id: &str) -> Result<Option<(TaskImage, Vec<u8>)>, ChangeError> {
        match self.store().read_task_image(id) {
            Err(TaskError::TaskImageElsewhere) => Ok(None),
            other => Ok(Some(other?)),
        }
    }

    /// Keeps fetched bytes, so the notes open without waiting next time.
    pub fn keep_image(&self, id: &str, bytes: &[u8]) -> Result<TaskImage, ChangeError> {
        Ok(self.copy.keep_image_bytes(id, bytes)?)
    }

    pub fn outside_changes(&self, seen: Option<i64>) -> Result<OutsideChanges, TaskError> {
        self.copy.outside_changes(seen)
    }

    pub fn status(&self) -> Status {
        let offline = lock(&self.connection)
            .lost_since
            .is_some_and(|since| since.elapsed() >= self.grace);
        Status {
            offline,
            loading: !self.copy.is_loaded().unwrap_or(false),
            pending: self.copy.pending().map(|p| p.len()).unwrap_or(0),
            kept: self.kept,
        }
    }

    /// Tells the app the status when it changed. A driver calls it while it
    /// waits, since the grace passes on its own.
    pub fn publish_status(&self) {
        let status = self.status();
        let mut last = lock(&self.last_status);
        if *last != Some(status) {
            *last = Some(status);
            drop(last);
            self.emit(Event::Status(status));
        }
    }

    /// Ends both jobs.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn emit(&self, event: Event) {
        (self.listener)(event);
    }

    /// What an answer that is not about the line means, whichever job got it.
    fn told_to_stop_or_wait(&self, error: &RemoteError) -> Option<Then> {
        match error {
            RemoteError::SignedOut => {
                self.stop();
                self.emit(Event::SignedOut);
                Some(Then::Stop)
            }
            RemoteError::RateLimited(wait) => Some(Then::Pause(*wait)),
            _ => None,
        }
    }

    /// What a failed try means for its job.
    fn failed(&self, error: RemoteError, retry: &Mutex<Backoff>) -> Then {
        match self.told_to_stop_or_wait(&error) {
            Some(then) => then,
            None => {
                lock(&self.connection)
                    .lost_since
                    .get_or_insert_with(Instant::now);
                self.publish_status();
                Then::Retry(lock(retry).next())
            }
        }
    }

    // --- Sending ----------------------------------------------------------

    /// The oldest unanswered change, or `None` when nothing waits: look
    /// again after a change, once the feed opens, or after [`LOOK_AGAIN`].
    pub fn outgoing(&self) -> Option<Outgoing> {
        if self.stopped() || !self.copy.is_loaded().unwrap_or(false) {
            return None;
        }
        let change = self.copy.unanswered().ok()?.into_iter().next()?;
        let body = if change.is_image() {
            self.copy.image_bytes(&change.client_change_id).ok()
        } else {
            None
        };
        Some(Outgoing {
            change,
            body,
            sent_at: self.copy.now(),
        })
    }

    /// The Account's answer to `outgoing`, or why there is none.
    pub fn sent(&self, outgoing: &Outgoing, answer: Result<Outcome, RemoteError>) -> Then {
        let change = &outgoing.change;
        let answered = match answer {
            Ok(outcome) => {
                self.reached();
                self.measure(outgoing.sent_at, outcome.now);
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
                // The follower rebuilds; the feed's own resync wakes this.
                return Then::Retry(LOOK_AGAIN);
            }
            Err(other) => return self.failed(other, &self.send_retry),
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
            Err(error) => return self.failed(core(error), &self.send_retry),
        }
        lock(&self.send_retry).reset();
        self.publish_status();
        Then::Now
    }

    fn reached(&self) {
        let mut connection = lock(&self.connection);
        if connection.following {
            connection.lost_since = None;
        }
    }

    /// Keeps the Account's clock against this device's, measured from one
    /// answer: half the round trip is taken as the way back.
    fn measure(&self, sent_at: i64, account_now: Option<i64>) {
        let Some(account_now) = account_now else {
            return;
        };
        let received_at = self.copy.now();
        let midway = sent_at + (received_at - sent_at) / 2;
        let _ = self.copy.set_clock_offset(account_now - midway);
    }

    /// Tells the window once what a change of this device's left.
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

    // --- Following --------------------------------------------------------

    /// What to read next. The copy is built when it never was, and again
    /// after a resync; a build cut short goes on where it stopped.
    pub fn follow(&self) -> Result<Follow, RemoteError> {
        let mut state = lock(&self.follow_state);
        let asked = self.rebuild.swap(false, Ordering::SeqCst);
        if asked || (state.building.is_none() && !self.copy.is_loaded().map_err(core)?) {
            let restored = self.restored.swap(false, Ordering::SeqCst);
            self.publish_status();
            self.copy.begin_rebuild(restored).map_err(core)?;
            state.building = Some(Building {
                tables: fed_tables(),
                table: 0,
                after: None,
                first: None,
            });
            self.publish_status();
        }
        Ok(match &state.building {
            Some(building) => Follow::Rows {
                table: building.tables[building.table],
                after: building.after.clone(),
                limit: ROWS_PAGE,
            },
            None => Follow::Feed {
                after: self.copy.last_seq().map_err(core)?,
            },
        })
    }

    /// The page [`Engine::follow`] asked for. The last one ends the build:
    /// the Pending Changes are replayed on top, or after a Restore kept as
    /// Overwritten Versions instead.
    pub fn rows(&self, page: &RowsPage) -> Result<(), RemoteError> {
        let mut state = lock(&self.follow_state);
        let Some(building) = state.building.as_mut() else {
            return Ok(());
        };
        building.first.get_or_insert(page.last_seq);
        self.copy.load_rows(page).map_err(core)?;
        let first_page = building.after.is_none();
        building.after = page.next_after.clone();
        let table = building.tables[building.table];
        if building.after.is_none() {
            building.table += 1;
        }
        if building.table < building.tables.len() {
            // What a screen shows first, as soon as it is there.
            let shown = matches!(table, "lists" | "note_folders" | "tasks" | "notes");
            if shown && (first_page || building.after.is_none()) && !page.rows.is_empty() {
                self.emit(Event::Filling(table));
            }
            return Ok(());
        }
        let first = building.first.unwrap_or(0);
        self.copy.finish_rebuild(first).map_err(core)?;
        state.building = None;
        drop(state);
        self.emit(Event::Rebuilt);
        self.publish_status();
        Ok(())
    }

    /// The feed is open: the device is back online. What waited goes now.
    pub fn following(&self) {
        {
            let mut connection = lock(&self.connection);
            connection.following = true;
            connection.lost_since = None;
        }
        let mut state = lock(&self.follow_state);
        state.live = false;
        state.batch.clear();
        drop(state);
        self.publish_status();
    }

    /// One message of the open feed. `false` ends this feed: follow anew.
    pub fn heard(&self, message: FeedMessage) -> Result<bool, RemoteError> {
        let mut state = lock(&self.follow_state);
        match message {
            FeedMessage::Entry(entry) => {
                state.batch.push(entry);
                // At once while live; in larger steps while catching up.
                if state.live || state.batch.len() >= CATCH_UP {
                    self.apply(&mut state.batch)?;
                }
                Ok(true)
            }
            FeedMessage::CaughtUp(_) | FeedMessage::Idle => {
                state.live = true;
                self.apply(&mut state.batch)?;
                drop(state);
                self.publish_status();
                Ok(!self.rebuild.load(Ordering::SeqCst))
            }
            FeedMessage::Resync { restored, .. } => {
                self.apply(&mut state.batch)?;
                if restored {
                    self.restored.store(true, Ordering::SeqCst);
                }
                self.rebuild.store(true, Ordering::SeqCst);
                Ok(false)
            }
        }
    }

    /// The feed, or a try to read a page or open it, ended this way.
    pub fn ended(&self, result: Result<(), RemoteError>) -> Then {
        {
            let mut connection = lock(&self.connection);
            connection.following = false;
            connection.lost_since.get_or_insert_with(Instant::now);
        }
        match result {
            Ok(()) => {
                lock(&self.follow_state).retry.reset();
                Then::Now
            }
            Err(error) => self.told_to_stop_or_wait(&error).unwrap_or_else(|| {
                self.publish_status();
                Then::Pause(lock(&self.follow_state).retry.next())
            }),
        }
    }

    fn apply(
        &self,
        batch: &mut Vec<tasknotes_core::commands::FeedEntry>,
    ) -> Result<(), RemoteError> {
        if batch.is_empty() {
            return Ok(());
        }
        let entries = std::mem::take(batch);
        let applied = self.copy.apply_feed(&entries).map_err(core)?;
        if applied.overwritten > 0 {
            self.emit(Event::Overwritten(applied.overwritten));
        }
        self.emit(Event::Applied(applied));
        self.publish_status();
        Ok(())
    }
}
