//! A signed-in desktop (ADR 0016): the [`Engine`] every device shares,
//! driven by two threads.
//! - **The sender** sends Pending Changes in order, one after the other's
//!   answer, and hands each answer to the engine.
//! - **The follower** builds the copy when it must be, then keeps the change
//!   feed open and hands over each message.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tasknotes_core::device_copy::{DeviceCopy, OutsideChanges};
use tasknotes_core::task_images::{AddTaskImage, TaskImage};
use tasknotes_core::tasks::{TaskError, TaskStore};

use crate::draft_images::DraftImages;
pub use crate::engine::{
    ChangeError, Engine, Event, OFFLINE_GRACE, OFFLINE_REASON, ONLINE_ONLY, Status,
};
use crate::engine::{Follow, LOOK_AGAIN, Then};
use crate::remote::{Remote, RemoteError};

/// What kind of change the person makes. Every kind is taken Offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Edit,
    QuickCapture,
    PomodoroSession,
}

struct Shared {
    engine: Engine,
    remote: Box<dyn Remote>,
    /// Woken when a change waits to be sent.
    wake: (Mutex<bool>, Condvar),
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
                engine: Engine::new(copy, true, grace, listener),
                remote,
                wake: (Mutex::new(false), Condvar::new()),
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
        self.shared.engine.store()
    }

    pub fn copy(&self) -> &DeviceCopy {
        self.shared.engine.copy()
    }

    /// Makes a change at once on the copy and sends it.
    pub fn change(
        &self,
        _kind: ChangeKind,
        command: &str,
        args: Value,
    ) -> Result<Value, ChangeError> {
        let answer = self.shared.engine.change(command, args);
        self.shared.wake_sender();
        answer
    }

    /// Adds an image under `id`, kept on the copy and uploaded.
    pub fn add_image(&self, id: &str, input: AddTaskImage) -> Result<Value, ChangeError> {
        let answer = self.shared.engine.add_image(id, input);
        self.shared.wake_sender();
        answer
    }

    /// Runs a command of the window's ([`crate::window`]); `None` when it is
    /// not one of the shared ones.
    pub fn window(&self, command: &str, args: &Value) -> Option<Result<Value, String>> {
        let answer = crate::window::call(&self.shared.engine, command, args);
        if crate::window::is_change(command) {
            self.shared.wake_sender();
        }
        answer
    }

    /// Adds a Task with the images pasted into its notes.
    pub fn create_task(&self, drafts: &DraftImages, args: &Value) -> Result<Value, String> {
        let answer = crate::window::create_task(&self.shared.engine, drafts, args);
        self.shared.wake_sender();
        answer
    }

    /// An image and its bytes; bytes the copy has only described are
    /// fetched once and kept, so the notes open without waiting next time.
    pub fn read_image(&self, id: &str) -> Result<(TaskImage, Vec<u8>), ChangeError> {
        if let Some(found) = self.shared.engine.image(id)? {
            return Ok(found);
        }
        let bytes = self
            .shared
            .remote
            .image(id)
            .map_err(|_| ChangeError::Core(TaskError::TaskImageElsewhere))?;
        let image = self.shared.engine.keep_image(id, &bytes)?;
        Ok((image, bytes))
    }

    pub fn status(&self) -> Status {
        self.shared.engine.status()
    }

    pub fn outside_changes(&self, seen: Option<i64>) -> Result<OutsideChanges, TaskError> {
        self.shared.engine.outside_changes(seen)
    }

    /// Stops both threads and waits for them.
    pub fn close(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        self.shared.engine.stop();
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
    fn wake_sender(&self) {
        let (flag, condvar) = &self.wake;
        *flag.lock().unwrap_or_else(|p| p.into_inner()) = true;
        condvar.notify_all();
    }

    /// Waits up to `timeout`, or until a change waits to be sent.
    fn wait_for_wake(&self, timeout: Duration) {
        let (flag, condvar) = &self.wake;
        let guard = flag.lock().unwrap_or_else(|p| p.into_inner());
        let (mut guard, _) = condvar
            .wait_timeout_while(guard, timeout, |woken| !*woken && !self.engine.stopped())
            .unwrap_or_else(|p| p.into_inner());
        *guard = false;
    }

    /// Sleeps up to `pause`, waking early to stop.
    fn pause(&self, pause: Duration) {
        let until = Instant::now() + pause;
        while !self.engine.stopped() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
            self.engine.publish_status();
        }
    }

    fn send_loop(&self) {
        while !self.engine.stopped() {
            let Some(outgoing) = self.engine.outgoing() else {
                self.wait_for_wake(LOOK_AGAIN);
                self.engine.publish_status();
                continue;
            };
            let answer = self.remote.send(&outgoing.change, outgoing.body.clone());
            match self.engine.sent(&outgoing, answer) {
                Then::Now => {}
                Then::Retry(wait) => self.wait_for_wake(wait),
                Then::Pause(wait) => self.pause(wait),
                Then::Stop => return,
            }
            self.engine.publish_status();
        }
    }

    fn follow_loop(&self) {
        while !self.engine.stopped() {
            match self.engine.ended(self.follow_once()) {
                Then::Now => {}
                Then::Retry(wait) | Then::Pause(wait) => self.pause(wait),
                Then::Stop => return self.wake_sender(),
            }
        }
    }

    /// Builds the copy if it must be, then follows the feed until the
    /// socket ends, a resync is asked for, or the session stops.
    fn follow_once(&self) -> Result<(), RemoteError> {
        while !self.engine.stopped() {
            let after = match self.engine.follow()? {
                Follow::Rows {
                    table,
                    after,
                    limit,
                } => {
                    let page = self.remote.rows(table, after.as_ref(), limit)?;
                    self.engine.rows(&page)?;
                    continue;
                }
                Follow::Feed { after } => after,
            };
            let mut feed = self.remote.follow(after)?;
            self.engine.following();
            // A change waiting since before the connection came back goes now.
            self.wake_sender();
            while !self.engine.stopped() {
                if !self.engine.heard(feed.next()?)? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}
