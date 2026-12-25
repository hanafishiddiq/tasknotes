use account::Desk;
use serde_json::Value;
use tasknotes_client::draft_images::DraftImages;
use tasknotes_client::window;
use tasknotes_core::task_images::AddTaskImage;
use tauri::{Manager, State};

mod account;
mod data;
#[cfg(desktop)]
mod macos_notifications;
#[cfg(desktop)]
mod platform;
#[cfg(desktop)]
mod pomodoro;
#[cfg(desktop)]
mod pomodoro_state;
#[cfg(feature = "qa-probe")]
mod qa_probe;
#[cfg(desktop)]
mod quick_capture;
mod quit;
#[cfg(desktop)]
mod shell;
#[cfg(desktop)]
mod shell_settings;
#[cfg(desktop)]
mod shell_state;
#[cfg(desktop)]
mod window_place;

/// Answers a command the Mac app shares with the website
/// ([`tasknotes_client::window`]) from this Mac's Device Copy, or hands the
/// call back when it is one of the app's own.
fn shared_command(invoke: tauri::ipc::Invoke) -> Option<tauri::ipc::Invoke> {
    let command = invoke.message.command();
    if command != "create_task" && !window::is_shared(command) {
        return Some(invoke);
    }
    let nothing = Value::Null;
    let args = match invoke.message.payload() {
        tauri::ipc::InvokeBody::Json(args) => args,
        tauri::ipc::InvokeBody::Raw(_) => &nothing,
    };
    let webview = invoke.message.webview_ref();
    let answer = webview.state::<Desk>().signed().and_then(|signed| {
        if command == "create_task" {
            signed
                .session
                .create_task(&webview.state::<DraftImages>(), args)
        } else {
            signed
                .session
                .window(command, args)
                .unwrap_or(Ok(Value::Null))
        }
    });
    invoke.resolver.respond(answer.map_err(Into::into));
    None
}

/// The app's own commands, with the shared ones in front.
fn with_shared_commands(
    own: impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    move |invoke| shared_command(invoke).is_none_or(&own)
}

/// Keeps an image pasted into the notes of a Task not yet added (batch 5):
/// raw bytes, the type in the `media-type` header. Answers the key the notes
/// name it by until Add task.
#[tauri::command]
fn stage_task_image(
    drafts: State<'_, DraftImages>,
    request: tauri::ipc::Request<'_>,
) -> Result<String, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The image must be sent as raw bytes".into());
    };
    let media_type = request
        .headers()
        .get("media-type")
        .and_then(|value| value.to_str().ok())
        .ok_or("Missing media-type")?;
    drafts
        .stage(media_type.to_owned(), bytes.clone())
        .map_err(|error| error.to_string())
}

/// Keeps an image pasted or dropped into a Task's notes (batch 4). The bytes
/// come as the raw request body, never as JSON numbers; the Task and the
/// image's type come in the `task-id` and `media-type` headers.
#[tauri::command]
fn add_task_image(
    desk: State<'_, Desk>,
    request: tauri::ipc::Request<'_>,
) -> Result<Value, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The image must be sent as raw bytes".into());
    };
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .ok_or_else(|| format!("Missing {name}"))
    };
    let input = AddTaskImage {
        task_id: header("task-id")?,
        media_type: header("media-type")?,
        bytes: bytes.clone(),
    };
    // The image's id is chosen here, so the Account keeps the same one.
    desk.signed()?
        .session
        .add_image(&uuid::Uuid::new_v4().to_string(), input)
        .map_err(|error| error.to_string())
}

/// An image's bytes, raw, for the window to draw.
#[tauri::command]
fn read_task_image(desk: State<'_, Desk>, id: String) -> Result<tauri::ipc::Response, String> {
    let (_, bytes) = desk
        .signed()?
        .session
        .read_image(&id)
        .map_err(|error| error.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder.plugin(shell::shortcut_plugin());
    builder
        .manage(quit::QuitState::default())
        .manage(DraftImages::default())
        // A page loaded afresh (a restore reloads it) holds no draft: images
        // waiting for a new Task's Add are let go, so none are kept for good.
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Started
                && let Some(drafts) = webview.try_state::<DraftImages>()
            {
                drafts.clear();
            }
        })
        .menu(quit::menu)
        .on_menu_event(quit::on_menu_event)
        .on_window_event(|window, event| {
            // The main window's place is followed and written before anything
            // below hides it or quits.
            #[cfg(desktop)]
            window_place::on_window_event(window, event);
            // With menu-bar mode on, closing hides the window instead of quitting.
            #[cfg(desktop)]
            if shell::on_window_event(window, event) {
                return;
            }
            quit::on_window_event(window, event);
        })
        .setup(|app| {
            // Data is private to this macOS user, never kept in the public source repository.
            let app_data_dir = app.path().app_data_dir()?;
            // A debug-only override keeps synthetic tests separate from personal data.
            // Release always uses the OS-managed private application directory.
            #[cfg(debug_assertions)]
            let app_data_dir = std::env::var_os("TASKNOTES_DEV_DATA_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or(app_data_dir);
            #[cfg(feature = "qa-probe")]
            let app_data_dir = qa_probe::prepare(app.handle(), app_data_dir)?;
            // Signed in, everything is the Account's (ADR 0016): no local
            // Backups any more, and the data from before Accounts is only
            // read, to move it.
            account::open(app.handle(), &app_data_dir, account::secrets());
            data::follow_time_zone(app.handle().clone());
            #[cfg(desktop)]
            window_place::start(app.handle(), &app_data_dir);
            #[cfg(desktop)]
            shell::start(app.handle(), app_data_dir);
            Ok(())
        })
        .invoke_handler(with_shared_commands(tauri::generate_handler![
            stage_task_image,
            add_task_image,
            read_task_image,
            data::list_snapshots,
            data::take_snapshot,
            data::restore_snapshot,
            data::adopt_restored_data,
            data::export_data,
            account::account_state,
            account::sign_in,
            account::cancel_sign_in,
            account::sign_out,
            account::set_display_name,
            account::list_agent_keys,
            account::create_agent_key,
            account::revoke_agent_key,
            account::prepare_move,
            account::send_move,
            quit::quit_ready,
            #[cfg(feature = "qa-probe")]
            qa_probe::qa_report,
            #[cfg(feature = "qa-probe")]
            qa_probe::qa_probe_active,
            #[cfg(desktop)]
            shell::get_shell_settings,
            #[cfg(desktop)]
            shell::set_keep_in_menu_bar,
            #[cfg(desktop)]
            shell::set_quick_capture,
            #[cfg(desktop)]
            shell::take_quick_capture,
            #[cfg(desktop)]
            shell::take_launch_notice,
            #[cfg(desktop)]
            shell::set_pomodoro_durations,
            #[cfg(desktop)]
            shell::take_pomodoro_tip,
            #[cfg(desktop)]
            pomodoro::pomodoro_state,
            #[cfg(desktop)]
            pomodoro::pomodoro_command,
            #[cfg(desktop)]
            shell::set_pomodoro_silent,
            #[cfg(desktop)]
            pomodoro::open_notification_settings,
            #[cfg(desktop)]
            pomodoro::notification_permission,
            #[cfg(desktop)]
            pomodoro::turn_on_notifications
        ]))
        .build(tauri::generate_context!())
        .expect("Unable to launch Tasknotes")
        .run(on_run_event);
}

/// Clicking the Dock icon brings back a window hidden to the menu bar. Other
/// systems reopen from the tray item, so there is nothing to do there. As the
/// app ends, however it quits, a running Pomodoro Session and the window's
/// place are stored.
#[cfg_attr(not(desktop), allow(unused_variables))]
fn on_run_event(app: &tauri::AppHandle, event: tauri::RunEvent) {
    #[cfg(desktop)]
    if let tauri::RunEvent::Exit = event {
        pomodoro::save_on_quit(app);
        window_place::save_on_quit(app);
        return;
    }
    #[cfg(target_os = "macos")]
    if let tauri::RunEvent::Reopen {
        has_visible_windows: false,
        ..
    } = event
    {
        shell::show_main_window(app);
    }
}
