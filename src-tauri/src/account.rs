//! The Mac app inside an Account (batch 6, Ticket 03; ADR 0016, 0017, 0020).
//!
//! Every read goes to this Mac's Device Copy, with no network on the path of
//! a click; every change is made on the copy at once and sent as a Pending
//! Change ([`tasknotes_client::session`]). Signed out there is no copy and
//! no data: the window shows the sign-in. The data from before Accounts
//! (`tasknotes.db`) is never opened for writing; it is only read, once, to
//! move it into an empty Account.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};
use tasknotes_client::keychain::Secrets;
use tasknotes_client::moving::{self, Moved, Prepared, Report};
use tasknotes_client::online::{NewAgentKey, Online};
use tasknotes_client::remote::HttpRemote;
use tasknotes_client::session::{ChangeKind, Event, OFFLINE_GRACE, Session, Status};
use tasknotes_client::sign_in::SignIn;
use tasknotes_client::signed::{Place, Saved};
use tasknotes_core::device_copy::DeviceCopy;
use tasknotes_core::directory::{AccountInfo, AgentKeyInfo};
use tasknotes_core::tasks::{TaskError, TaskStore};
use tauri::{AppHandle, Emitter, Manager, Runtime, State, Wry};

/// Where Tasknotes online is (spec Q8).
const ORIGIN: &str = "https://tasknotes.adamaja.store";
/// Sent to every window when something about the Account changes.
pub const ACCOUNT_EVENT: &str = "tasknotes://account";
/// How long a sign-in waits for the browser.
const SIGN_IN_WAIT: Duration = Duration::from_secs(10 * 60);
/// What a read or a change says while signed out.
const SIGNED_OUT: &str = "Sign in to Tasknotes to see your Tasks and Notes";
/// What they say while [`open`] is not done yet.
const OPENING: &str = "Tasknotes is still opening your Account; try again in a moment";

/// This Mac's Account, if it is signed in to one.
pub struct Desk<R: Runtime = Wry> {
    app: AppHandle<R>,
    place: Place,
    origin: String,
    secrets: Box<dyn Secrets>,
    signed: RwLock<SignedIn>,
    /// The sign-in under way can be cancelled.
    signing_in: Mutex<Option<Arc<AtomicBool>>>,
    /// The move read and waiting for the person's go-ahead.
    prepared: Mutex<Option<Prepared>>,
}

/// Whether this Mac is signed in.
enum SignedIn {
    /// Not known until [`open`] is done.
    Opening,
    No,
    To(Arc<Signed>),
}

impl SignedIn {
    /// Signs out, and hands back the Account that was signed in to.
    fn end(&mut self) -> Option<Arc<Signed>> {
        match std::mem::replace(self, Self::No) {
            Self::To(signed) => Some(signed),
            Self::Opening | Self::No => None,
        }
    }
}

/// One signed-in Account.
pub struct Signed {
    pub saved: Saved,
    pub session: Session,
    pub online: Online,
}

/// What the window knows of the Account.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountState {
    /// Not known yet: the Keychain has not answered, or the copy is being
    /// opened. `{"kind": "opened"}` follows.
    pub opening: bool,
    pub signed_in: bool,
    pub account: Option<AccountInfo>,
    pub origin: String,
    pub status: Option<Status>,
    /// There is data from before Accounts that has not been moved.
    pub can_move: bool,
    pub moved: Option<Moved>,
}

/// The counts the window shows before the person moves the data.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovePreview {
    pub before: moving::Counts,
    pub backup: std::path::PathBuf,
}

/// Opens the Account this Mac is signed in to, if any, on a thread of its own
/// and tells the window once that is done.
///
/// Never on the main thread: macOS may ask the person before it hands over the
/// device session (after each install, as an ad-hoc signature changes with the
/// build), and the Keychain call lasts until they answer. WebKit needs the main
/// thread to start the window's page; kept waiting long enough, it gives the
/// page up and the window stays white until the app is opened again.
pub fn open<R: Runtime>(app: &AppHandle<R>, data_dir: &std::path::Path, secrets: Box<dyn Secrets>) {
    app.manage(Desk {
        app: app.clone(),
        place: Place::new(data_dir),
        origin: origin(),
        secrets,
        signed: RwLock::new(SignedIn::Opening),
        signing_in: Mutex::new(None),
        prepared: Mutex::new(None),
    });
    let app = app.clone();
    std::thread::Builder::new()
        .name("tasknotes-opening".into())
        .spawn(move || {
            app.state::<Desk<R>>().open_saved();
            let _ = app.emit(ACCOUNT_EVENT, json!({"kind": "opened"}));
        })
        .expect("Unable to start the thread that opens the Account");
}

impl<R: Runtime> Desk<R> {
    fn open_saved(&self) {
        let mut signed = SignedIn::No;
        if let Some((saved, token)) = self.place.signed_in(self.secrets.as_ref()) {
            match self.start(saved, &token) {
                Ok(opened) => signed = SignedIn::To(opened),
                Err(error) => eprintln!("Tasknotes could not open this Mac's copy: {error}"),
            }
        }
        *self.signed.write().expect("account") = signed;
    }

    /// Whether it is not known yet if this Mac is signed in.
    pub fn opening(&self) -> bool {
        matches!(*self.signed.read().expect("account"), SignedIn::Opening)
    }

    /// Signing in or out waits until it is known what there is to replace.
    fn opened(&self) -> Result<(), String> {
        if self.opening() {
            return Err(OPENING.into());
        }
        Ok(())
    }

    fn start(&self, saved: Saved, token: &str) -> Result<Arc<Signed>, String> {
        let account = saved.account.id.clone();
        let copy = DeviceCopy::open(&self.place.copy_path(&account), &account)
            .map_err(|e| e.to_string())?;
        // Who wrote an Overwritten Version, as Settings shows it.
        copy.set_device_name(&device_name())
            .map_err(|e| e.to_string())?;
        let remote = HttpRemote::new(&saved.origin, &account, token);
        let app = self.app.clone();
        let mut session = Session::new(copy, Box::new(remote), OFFLINE_GRACE, move |event| {
            tell_windows(&app, &event);
        });
        session.start();
        Ok(Arc::new(Signed {
            online: Online::new(&saved.origin, &account, token),
            saved,
            session,
        }))
    }

    /// The signed-in Account, or why there is none.
    pub fn signed(&self) -> Result<Arc<Signed>, String> {
        match &*self.signed.read().expect("account") {
            SignedIn::To(signed) => Ok(Arc::clone(signed)),
            SignedIn::Opening => Err(OPENING.into()),
            SignedIn::No => Err(SIGNED_OUT.into()),
        }
    }

    /// Reads from the Device Copy.
    pub fn read<T>(
        &self,
        read: impl FnOnce(&TaskStore) -> Result<T, TaskError>,
    ) -> Result<T, String> {
        let signed = self.signed()?;
        read(signed.session.store()).map_err(|error| error.to_string())
    }

    /// Makes a change on the copy at once and sends it; its answer is the
    /// one the window got before Accounts.
    pub fn change(&self, kind: ChangeKind, command: &str, args: Value) -> Result<Value, String> {
        self.signed()?
            .session
            .change(kind, command, args)
            .map_err(|error| error.to_string())
    }

    pub fn state(&self) -> AccountState {
        let (opening, signed) = match &*self.signed.read().expect("account") {
            SignedIn::Opening => (true, None),
            SignedIn::No => (false, None),
            SignedIn::To(signed) => (false, Some(Arc::clone(signed))),
        };
        let old = self.place.before_accounts();
        let moved = moving::moved(&old);
        AccountState {
            opening,
            signed_in: signed.is_some(),
            account: signed.as_ref().map(|s| s.saved.account.clone()),
            origin: self.origin.clone(),
            status: signed.as_ref().map(|s| s.session.status()),
            can_move: old.is_file() && moved.is_none(),
            moved,
        }
    }

    fn sign_in(&self) -> Result<AccountState, String> {
        self.opened()?;
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(earlier) = self
            .signing_in
            .lock()
            .expect("sign-in")
            .replace(Arc::clone(&cancel))
        {
            earlier.store(true, Ordering::SeqCst);
        }
        let started = SignIn::start(&self.origin).map_err(|e| e.to_string())?;
        open_in_browser(&started.url)?;
        let session = started
            .finish(SIGN_IN_WAIT, &cancel)
            .map_err(|e| e.to_string())?;
        let saved = Saved {
            origin: self.origin.clone(),
            account: session.account,
        };
        // Another Account's copy, if any, stays as it is: only signing out,
        // after the window said what goes, removes a copy.
        self.place
            .sign_in(&saved, &session.token, self.secrets.as_ref())?;
        let signed = self.start(saved, &session.token)?;
        let mut kept = self.signed.write().expect("account");
        if let Some(previous) = kept.end() {
            close_later(previous);
        }
        *kept = SignedIn::To(signed);
        drop(kept);
        Ok(self.state())
    }

    /// Ends the session online when it can, then forgets it here with the
    /// copy. The window has said what goes (unsent changes) first.
    fn sign_out(&self) -> Result<AccountState, String> {
        self.opened()?;
        let signed = self.signed.write().expect("account").end();
        if let Some(signed) = signed {
            if let Err(error) = signed.online.sign_out() {
                eprintln!("Tasknotes could not end the session online: {error}");
            }
            close_now(signed);
        }
        self.place.sign_out(self.secrets.as_ref())?;
        Ok(self.state())
    }

    /// Called when the Account said the session ended (signed out
    /// elsewhere, Account Deletion): the copy stays for a sign-in again.
    fn session_ended(&self) {
        if let Some(signed) = self.signed.write().expect("account").end() {
            close_later(signed);
        }
        let _ = self.secrets.remove();
    }
}

/// Closes a session off the thread that may be one of its own.
fn close_later(signed: Arc<Signed>) {
    std::thread::spawn(move || close_now(signed));
}

fn close_now(signed: Arc<Signed>) {
    if let Ok(signed) = Arc::try_unwrap(signed) {
        signed.session.close();
    }
}

/// This computer's name, as the person gave it ("Han's MacBook Air").
fn device_name() -> String {
    #[cfg(target_os = "macos")]
    let named = std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok());
    #[cfg(not(target_os = "macos"))]
    let named = std::env::var("COMPUTERNAME").ok();
    named
        .map(|name| name.trim().chars().take(60).collect::<String>())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "Mac"
            } else {
                "PC"
            }
            .into()
        })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// `TASKNOTES_URL` in a debug build (tests against `wrangler dev`); the
/// real address otherwise.
fn origin() -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("TASKNOTES_URL") {
        return url.trim_end_matches('/').to_owned();
    }
    ORIGIN.to_owned()
}

/// Where this Mac keeps its device session.
#[cfg(target_os = "macos")]
pub fn secrets() -> Box<dyn Secrets> {
    Box::new(tasknotes_client::keychain::Keychain::device_session())
}

#[cfg(not(target_os = "macos"))]
pub fn secrets() -> Box<dyn Secrets> {
    // Windows' Credential Manager is Ticket 06's.
    Box::new(tasknotes_client::keychain::InMemory::default())
}

fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open").arg(url).status();
    #[cfg(target_os = "windows")]
    let opened = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .status();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let opened = std::process::Command::new("xdg-open").arg(url).status();
    match opened {
        Ok(status) if status.success() => Ok(()),
        _ => Err("Tasknotes could not open your browser to sign in".into()),
    }
}

/// What the window hears of the session.
fn tell_windows<R: Runtime>(app: &AppHandle<R>, event: &Event) {
    let payload = match event {
        Event::Status(status) => json!({"kind": "status", "status": status}),
        Event::Applied(applied) => json!({"kind": "applied", "outside": applied.outside}),
        Event::Refused {
            command, refusal, ..
        } => {
            json!({"kind": "refused", "command": command, "code": refusal.code, "message": refusal.message})
        }
        Event::Overwritten(count) => json!({"kind": "overwritten", "count": count}),
        Event::Notice(notice) => json!({"kind": "notice", "notice": notice}),
        Event::Rebuilt => json!({"kind": "rebuilt"}),
        Event::SignedOut => {
            if let Some(desk) = app.try_state::<Desk<R>>() {
                desk.session_ended();
            }
            json!({"kind": "signedOut"})
        }
    };
    let _ = app.emit(ACCOUNT_EVENT, payload);
}

// --- Commands ---------------------------------------------------------------

#[tauri::command]
pub fn account_state(desk: State<'_, Desk>) -> AccountState {
    desk.state()
}

/// Opens the system browser and waits for it to come back to this Mac.
#[tauri::command(async)]
pub fn sign_in(desk: State<'_, Desk>) -> Result<AccountState, String> {
    desk.sign_in()
}

#[tauri::command]
pub fn cancel_sign_in(desk: State<'_, Desk>) {
    if let Some(cancel) = desk.signing_in.lock().expect("sign-in").take() {
        cancel.store(true, Ordering::SeqCst);
    }
}

#[tauri::command(async)]
pub fn sign_out(desk: State<'_, Desk>) -> Result<AccountState, String> {
    desk.sign_out()
}

#[tauri::command(async)]
pub fn set_display_name(desk: State<'_, Desk>, name: String) -> Result<AccountInfo, String> {
    let signed = desk.signed()?;
    let account = signed
        .online
        .set_display_name(&name)
        .map_err(|e| e.to_string())?;
    desk.place.update(&Saved {
        origin: signed.saved.origin.clone(),
        account: account.clone(),
    })?;
    Ok(account)
}

#[tauri::command(async)]
pub fn list_agent_keys(desk: State<'_, Desk>) -> Result<Vec<AgentKeyInfo>, String> {
    desk.signed()?.online.keys().map_err(|e| e.to_string())
}

/// The secret is in this answer only: the window shows it once.
#[tauri::command(async)]
pub fn create_agent_key(desk: State<'_, Desk>, name: String) -> Result<NewAgentKey, String> {
    desk.signed()?
        .online
        .create_key(&name)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn revoke_agent_key(desk: State<'_, Desk>, id: String) -> Result<(), String> {
    desk.signed()?
        .online
        .revoke_key(&id)
        .map_err(|e| e.to_string())
}

/// Reads the data from before Accounts and keeps its Backup; the window
/// shows the counts and asks before anything is sent.
#[tauri::command(async)]
pub fn prepare_move(desk: State<'_, Desk>) -> Result<MovePreview, String> {
    desk.signed()?;
    let prepared =
        moving::prepare(&desk.place.before_accounts(), now_ms()).map_err(|e| e.to_string())?;
    let preview = MovePreview {
        before: prepared.before.clone(),
        backup: prepared.backup.clone(),
    };
    *desk.prepared.lock().expect("move") = Some(prepared);
    Ok(preview)
}

/// Sends the prepared data into the Account and counts it there.
#[tauri::command(async)]
pub fn send_move(desk: State<'_, Desk>) -> Result<Report, String> {
    let signed = desk.signed()?;
    let prepared = desk
        .prepared
        .lock()
        .expect("move")
        .take()
        .ok_or("Read the data on this Mac first")?;
    match moving::send(
        &prepared,
        &signed.online,
        &signed.saved.account.id,
        now_ms(),
    ) {
        Ok(report) => Ok(report),
        Err(moving::MoveError::Mismatch(report)) => Err(format!(
            "The Account's rows do not match what was sent: {}",
            serde_json::to_string(&report).unwrap_or_default()
        )),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use tasknotes_core::directory::AccountInfo;
    use tauri::Listener;
    use tauri::test::{MockRuntime, mock_app};

    use super::*;

    /// A Keychain that answers only once the person did, as macOS's does.
    struct Asking(Mutex<Receiver<Option<String>>>);

    impl Secrets for Asking {
        fn get(&self) -> Result<Option<String>, String> {
            // Asked on the thread that starts the app, it gives up and the
            // tests fail rather than hang.
            let answer = self.0.lock().unwrap();
            Ok(answer.recv_timeout(Duration::from_secs(10)).unwrap_or(None))
        }
        fn set(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn remove(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn signed_in_mac() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let saved = Saved {
            // Nothing listens there: the copy opens, the Account stays away.
            origin: "http://127.0.0.1:9".into(),
            account: AccountInfo {
                id: "acct_synthetic".into(),
                email: "river@example.com".into(),
                display_name: "River".into(),
                time_zone: None,
                created_at: 1,
                last_active_at: 1,
                quota_bytes: 1_000_000,
                deleting_at: None,
            },
        };
        std::fs::write(
            dir.path().join("account.json"),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        dir
    }

    /// Opens a Mac signed in before whose Keychain is asking the person;
    /// `answer` is their answer. Returns what the window knew while it asked,
    /// and after.
    fn opened_by(answer: Option<String>) -> (AccountState, AccountState) {
        let dir = signed_in_mac();
        let app = mock_app();
        let (opened, heard) = channel();
        app.listen_any(ACCOUNT_EVENT, move |event| {
            if event.payload().contains("\"opened\"") {
                opened.send(()).unwrap();
            }
        });
        let (person, keychain) = channel();

        // Were the Keychain asked on this thread, as it once was, this call
        // would not come back before the answer below.
        open(
            app.handle(),
            dir.path(),
            Box::new(Asking(Mutex::new(keychain))),
        );
        let desk = app.state::<Desk<MockRuntime>>();
        let asking = desk.state();
        assert_eq!(desk.signed().err().as_deref(), Some(OPENING));
        assert_eq!(desk.sign_in().err().as_deref(), Some(OPENING));
        assert!(heard.try_recv().is_err());

        person.send(answer).unwrap();
        heard.recv_timeout(Duration::from_secs(20)).unwrap();
        (asking, desk.state())
    }

    #[test]
    fn the_app_starts_while_the_keychain_waits_for_the_person() {
        let (asking, after) = opened_by(Some("tns_synthetic".into()));
        assert!(asking.opening && !asking.signed_in);
        assert!(!after.opening && after.signed_in);
        assert_eq!(after.account.unwrap().id, "acct_synthetic");
    }

    #[test]
    fn without_the_session_the_window_goes_to_the_sign_in() {
        let (asking, after) = opened_by(None);
        assert!(asking.opening);
        assert!(!after.opening && !after.signed_in);
    }
}
