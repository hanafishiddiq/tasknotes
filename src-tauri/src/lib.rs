use account::Desk;
use serde_json::{Value, json};
use tasknotes_client::session::ChangeKind;
use tasknotes_core::bulk::PendingBulkRequest;
use tasknotes_core::device_copy::OutsideChanges;
use tasknotes_core::links::{LinkPage, LinkedNote, LinkedTask};
use tasknotes_core::note_folders::NoteFolderPage;
use tasknotes_core::notes::{Note, NotePage, NoteQuery, NoteScope};
use tasknotes_core::overwritten::OverwrittenVersion;
use tasknotes_core::pomodoro::{HistoryRange, PomodoroHistoryPage, PomodoroTotals};
use tasknotes_core::removed::RemovedPage;
use tasknotes_core::subtasks::Subtask;
use tasknotes_core::task_images::AddTaskImage;
use tasknotes_core::task_images::DraftImage;
use tasknotes_core::tasks::{
    CreateTask, DifficultyFilter, ListPage, Priority, ProgressSequencePage, SortMode, TaskPage,
    TaskQuery, TaskView, UnfinishedCounts, ViewSort, WorkStatus,
};
use tauri::{Manager, State};

mod account;
mod data;
mod draft_images;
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

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn list_tasks(
    desk: State<'_, Desk>,
    limit: u32,
    cursor: Option<String>,
    sort: Option<SortMode>,
    view: Option<TaskView>,
    text: Option<String>,
    status: Option<WorkStatus>,
    priority: Option<Priority>,
    // A level's name, or "none" for only the Tasks with No Difficulty.
    difficulty: Option<DifficultyFilter>,
    // true: only Won't Do Tasks; false: only the others.
    wont_do: Option<bool>,
    tag: Option<String>,
    task_id: Option<String>,
    // true: leave Completed Tasks out (the view's Hide Completed).
    hide_completed: Option<bool>,
) -> Result<TaskPage, String> {
    let query = TaskQuery {
        sort: sort.unwrap_or_default(),
        task_id,
        hide_completed: hide_completed.unwrap_or(false),
        ..filtered_query(view, text, status, priority, difficulty, wont_do, tag)
    };
    desk.read(|store| store.query_tasks(&query, limit, cursor.as_deref()))
}

/// How many Tasks match a view and its filters: what "Show Completed (N)" says.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn count_tasks(
    desk: State<'_, Desk>,
    view: Option<TaskView>,
    text: Option<String>,
    status: Option<WorkStatus>,
    priority: Option<Priority>,
    difficulty: Option<DifficultyFilter>,
    wont_do: Option<bool>,
    tag: Option<String>,
) -> Result<i64, String> {
    let query = filtered_query(view, text, status, priority, difficulty, wont_do, tag);
    desk.read(|store| store.count_tasks(&query))
}

/// The view and filters a Task list and its count share, so the two cannot drift apart.
fn filtered_query(
    view: Option<TaskView>,
    text: Option<String>,
    status: Option<WorkStatus>,
    priority: Option<Priority>,
    difficulty: Option<DifficultyFilter>,
    wont_do: Option<bool>,
    tag: Option<String>,
) -> TaskQuery {
    TaskQuery {
        text: text.unwrap_or_default(),
        status,
        priority,
        difficulty,
        wont_do,
        tag,
        view: view.unwrap_or_default(),
        ..TaskQuery::default()
    }
}

#[tauri::command]
fn create_task(
    desk: State<'_, Desk>,
    drafts: State<'_, draft_images::DraftImages>,
    input: CreateTask,
    list_id: Option<String>,
    draft_images: Option<Vec<String>>,
) -> Result<Value, String> {
    // Adding a Task only adds: Quick Capture's, taken Offline too.
    let args = json!({"title": input.title, "description": input.description, "listId": list_id});
    let keys = draft_images.unwrap_or_default();
    if keys.is_empty() {
        return desk.change(ChangeKind::QuickCapture, "create_task", args);
    }
    // Images pasted into a new Task's notes (batch 5): checked first, then
    // the Task and each image the notes still show, under its own key.
    // Offline too: the bytes wait on this Mac and upload once back.
    let signed = desk.signed()?;
    // Every image is checked before the Task is added, so a refused one
    // leaves nothing behind; after that each is a change of its own.
    let images = drafts.take(&keys).map_err(|error| error.to_string())?;
    let images =
        DraftImage::shown_in(&input.description, images).map_err(|error| error.to_string())?;
    let task = desk.change(ChangeKind::QuickCapture, "create_task", args)?;
    let task_id = task["id"].as_str().unwrap_or_default().to_owned();
    for image in images {
        signed
            .session
            .add_image(
                &image.key,
                AddTaskImage {
                    task_id: task_id.clone(),
                    media_type: image.media_type,
                    bytes: image.bytes,
                },
            )
            .map_err(|error| error.to_string())?;
    }
    drafts.forget(&keys);
    Ok(task)
}

/// Keeps an image pasted into the notes of a Task not yet added (batch 5):
/// raw bytes, the type in the `media-type` header. Answers the key the notes
/// name it by until Add task.
#[tauri::command]
fn stage_task_image(
    drafts: State<'_, draft_images::DraftImages>,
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

#[tauri::command]
fn update_task(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "update_task", input)
}

#[tauri::command]
fn change_task(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "change_task", input)
}

#[tauri::command]
fn record_progress(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "record_progress", input)
}

#[tauri::command]
fn list_progress_entries(
    desk: State<'_, Desk>,
    task_id: String,
    limit: u32,
    before: Option<i64>,
) -> Result<ProgressSequencePage, String> {
    desk.read(|store| store.list_progress_entries_before(&task_id, limit, before))
}

#[tauri::command]
fn list_lists(
    desk: State<'_, Desk>,
    limit: u32,
    cursor: Option<String>,
    include_removed: Option<bool>,
) -> Result<ListPage, String> {
    desk.read(|store| store.list_lists(limit, cursor.as_deref(), include_removed.unwrap_or(false)))
}

#[tauri::command]
fn create_list(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "create_list", input)
}

/// An empty List inside another, at the bottom there (ADR 0009): the row's
/// "New List inside", as `list create --parent` and MCP `list_create`.
#[tauri::command]
fn create_sub_list(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "create_sub_list", input)
}

#[tauri::command]
fn rename_list(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "rename_list", input)
}

#[tauri::command]
fn reorder_list(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "reorder_list", input)
}

/// Puts a List, with the Lists inside it, under a parent and after a sibling
/// there, in one step: a sidebar drop (ADR 0009).
#[tauri::command]
fn place_list(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "place_list", input)
}

/// Moves a List into another (at the bottom there) or to the top level.
#[tauri::command]
fn move_list(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "move_list", input)
}

#[tauri::command]
fn set_list_style(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_list_style", input)
}

#[tauri::command]
fn set_note_folder_style(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_note_folder_style", input)
}

#[tauri::command]
fn set_list_removed(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_list_removed", input)
}

#[tauri::command]
fn reorder_task(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "reorder_task", input)
}

#[tauri::command]
fn view_sorts(desk: State<'_, Desk>) -> Result<Vec<ViewSort>, String> {
    desk.read(|store| store.view_sorts())
}

#[tauri::command]
fn set_view_sort(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_view_sort", input)
}

#[tauri::command]
fn move_task(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "move_task", input)
}

/// Shows a Task in one more List (batch 4): the same Task in each.
#[tauri::command]
fn show_task_in(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "show_task_in", input)
}

/// Takes a Task out of one List and leaves it in the others.
#[tauri::command]
fn hide_task_from(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "hide_task_from", input)
}

#[tauri::command]
fn update_task_details(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "update_task_details", input)
}

#[tauri::command]
fn list_notes(
    desk: State<'_, Desk>,
    limit: u32,
    cursor: Option<String>,
    folder: Option<NoteScope>,
    text: Option<String>,
) -> Result<NotePage, String> {
    let query = NoteQuery {
        text: text.unwrap_or_default(),
        folder: folder.unwrap_or_default(),
    };
    desk.read(|store| store.query_notes(&query, limit, cursor.as_deref()))
}

#[tauri::command]
fn get_note(desk: State<'_, Desk>, id: String) -> Result<Option<Note>, String> {
    desk.read(|store| store.get_note(&id))
}

#[tauri::command]
fn create_note(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "create_note", input)
}

#[tauri::command]
fn move_note(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "move_note", input)
}

/// Exclude from AI: only this window, the person themself, can change it.
#[tauri::command]
fn set_note_exclude_from_ai(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_note_exclude_from_ai", input)
}

#[tauri::command]
fn set_note_pinned(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_note_pinned", input)
}

#[tauri::command]
fn list_note_folders(
    desk: State<'_, Desk>,
    parent_id: Option<String>,
    limit: u32,
    cursor: Option<String>,
) -> Result<NoteFolderPage, String> {
    desk.read(|store| store.list_note_folders(parent_id.as_deref(), limit, cursor.as_deref()))
}

#[tauri::command]
fn create_note_folder(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "create_note_folder", input)
}

#[tauri::command]
fn rename_note_folder(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "rename_note_folder", input)
}

#[tauri::command]
fn move_note_folder(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "move_note_folder", input)
}

#[tauri::command]
fn place_note_folder(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "place_note_folder", input)
}

/// Settings › Overwritten (ADR 0021): the values an edit made elsewhere
/// replaced, newest first; with `dismissed`, those put away too.
#[tauri::command]
fn list_overwritten(
    desk: State<'_, Desk>,
    dismissed: bool,
) -> Result<Vec<OverwrittenVersion>, String> {
    desk.read(|store| store.list_overwritten(dismissed))
}

#[tauri::command]
fn count_overwritten(desk: State<'_, Desk>) -> Result<i64, String> {
    desk.read(|store| store.count_overwritten())
}

/// Puts a kept value back; what it replaces is kept in turn.
#[tauri::command]
fn bring_back_overwritten(desk: State<'_, Desk>, id: String) -> Result<Value, String> {
    desk.change(
        ChangeKind::Edit,
        "bring_back_overwritten",
        json!({"id": id}),
    )
}

#[tauri::command]
fn dismiss_overwritten(desk: State<'_, Desk>, id: String) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "dismiss_overwritten", json!({"id": id}))
}

#[tauri::command]
fn undismiss_overwritten(desk: State<'_, Desk>, id: String) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "undismiss_overwritten", json!({"id": id}))
}

#[tauri::command]
fn update_note(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "update_note", input)
}

#[tauri::command]
fn link_note(desk: State<'_, Desk>, task_id: String, note_id: String) -> Result<Value, String> {
    desk.change(
        ChangeKind::Edit,
        "link_note",
        json!({"taskId": task_id, "noteId": note_id}),
    )
}

/// A Task's checklist (batch 4), in its order.
#[tauri::command]
fn list_subtasks(desk: State<'_, Desk>, task_id: String) -> Result<Vec<Subtask>, String> {
    desk.read(|store| store.list_subtasks(&task_id))
}

#[tauri::command]
fn add_subtask(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "add_subtask", input)
}

#[tauri::command]
fn update_subtask(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "update_subtask", input)
}

#[tauri::command]
fn move_subtask(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "move_subtask", input)
}

#[tauri::command]
fn remove_subtask(
    desk: State<'_, Desk>,
    id: String,
    expected_revision: i64,
) -> Result<Value, String> {
    desk.change(
        ChangeKind::Edit,
        "remove_subtask",
        json!({"id": id, "expectedRevision": expected_revision}),
    )
}

#[tauri::command]
fn restore_subtask(
    desk: State<'_, Desk>,
    id: String,
    expected_revision: i64,
) -> Result<Value, String> {
    desk.change(
        ChangeKind::Edit,
        "restore_subtask",
        json!({"id": id, "expectedRevision": expected_revision}),
    )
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

#[tauri::command]
fn unlink_note(desk: State<'_, Desk>, link_id: String) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "unlink_note", json!({"linkId": link_id}))
}

#[tauri::command]
fn restore_link(desk: State<'_, Desk>, link_id: String) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "restore_link", json!({"linkId": link_id}))
}

#[tauri::command]
fn list_task_notes(
    desk: State<'_, Desk>,
    task_id: String,
    limit: u32,
    cursor: Option<String>,
) -> Result<LinkPage<LinkedNote>, String> {
    desk.read(|store| store.list_task_notes(&task_id, limit, cursor.as_deref()))
}

#[tauri::command]
fn list_note_tasks(
    desk: State<'_, Desk>,
    note_id: String,
    limit: u32,
    cursor: Option<String>,
) -> Result<LinkPage<LinkedTask>, String> {
    desk.read(|store| store.list_note_tasks(&note_id, limit, cursor.as_deref()))
}

#[tauri::command]
fn set_task_removed(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_task_removed", input)
}

#[tauri::command]
fn set_note_removed(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_note_removed", input)
}

#[tauri::command]
fn set_note_folder_removed(desk: State<'_, Desk>, input: Value) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "set_note_folder_removed", input)
}

#[tauri::command]
fn list_removed(
    desk: State<'_, Desk>,
    text: String,
    limit: u32,
    cursor: Option<String>,
) -> Result<RemovedPage, String> {
    desk.read(|store| store.list_removed(&text, limit, cursor.as_deref()))
}

/// Bulk Changes an AI interface asked for, waiting for the person (owner
/// decision A). Only this window approves or declines; the rules are the
/// core's.
#[tauri::command]
fn list_pending_bulk_requests(desk: State<'_, Desk>) -> Result<Vec<PendingBulkRequest>, String> {
    desk.read(|store| store.pending_bulk_requests())
}

#[tauri::command]
fn count_pending_bulk_requests(desk: State<'_, Desk>) -> Result<i64, String> {
    desk.read(|store| store.count_pending_bulk_requests())
}

/// The whole Pomodoro daily history, newest day first, each session on the
/// clock it started on (one stored before schema v23 on the Account's time
/// zone).
#[tauri::command]
fn pomodoro_history(
    desk: State<'_, Desk>,
    limit: u32,
    cursor: Option<String>,
) -> Result<PomodoroHistoryPage, String> {
    let range = HistoryRange {
        from: None,
        to: None,
    };
    desk.read(|store| store.pomodoro_history(&range, limit, cursor.as_deref()))
}

/// Every stored session, counted as the history's days are: the Pomodoro
/// page's all-time totals (batch 3, Q42).
#[tauri::command]
fn pomodoro_totals(desk: State<'_, Desk>) -> Result<PomodoroTotals, String> {
    desk.read(|store| store.pomodoro_totals())
}

/// The unfinished Tasks of All tasks, the Inbox and each List: the numbers
/// beside the sidebar's folders (batch 3, Ticket 05).
#[tauri::command]
fn unfinished_counts(desk: State<'_, Desk>) -> Result<UnfinishedCounts, String> {
    desk.read(|store| store.unfinished_counts())
}

#[tauri::command]
fn outside_changes(desk: State<'_, Desk>, seen: Option<i64>) -> Result<OutsideChanges, String> {
    desk.signed()?
        .session
        .outside_changes(seen)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn approve_bulk_request(desk: State<'_, Desk>, id: String) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "approve_bulk_request", json!({"id": id}))
}

#[tauri::command]
fn decline_bulk_request(desk: State<'_, Desk>, id: String) -> Result<Value, String> {
    desk.change(ChangeKind::Edit, "decline_bulk_request", json!({"id": id}))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder.plugin(shell::shortcut_plugin());
    builder
        .manage(quit::QuitState::default())
        .manage(draft_images::DraftImages::default())
        // A page loaded afresh (a restore reloads it) holds no draft: images
        // waiting for a new Task's Add are let go, so none are kept for good.
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Started
                && let Some(drafts) = webview.try_state::<draft_images::DraftImages>()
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
        .invoke_handler(tauri::generate_handler![
            list_tasks,
            create_task,
            stage_task_image,
            update_task,
            change_task,
            record_progress,
            list_progress_entries,
            list_lists,
            create_list,
            create_sub_list,
            rename_list,
            reorder_list,
            place_list,
            move_list,
            set_list_style,
            set_list_removed,
            move_task,
            reorder_task,
            view_sorts,
            set_view_sort,
            update_task_details,
            list_notes,
            get_note,
            create_note,
            update_note,
            list_overwritten,
            count_overwritten,
            bring_back_overwritten,
            dismiss_overwritten,
            undismiss_overwritten,
            move_note,
            set_note_pinned,
            set_note_exclude_from_ai,
            list_note_folders,
            create_note_folder,
            rename_note_folder,
            place_note_folder,
            set_note_folder_style,
            move_note_folder,
            link_note,
            unlink_note,
            list_subtasks,
            add_subtask,
            update_subtask,
            move_subtask,
            remove_subtask,
            restore_subtask,
            show_task_in,
            hide_task_from,
            add_task_image,
            read_task_image,
            restore_link,
            list_task_notes,
            list_note_tasks,
            set_task_removed,
            set_note_removed,
            set_note_folder_removed,
            list_removed,
            pomodoro_history,
            pomodoro_totals,
            unfinished_counts,
            count_tasks,
            list_pending_bulk_requests,
            count_pending_bulk_requests,
            outside_changes,
            approve_bulk_request,
            decline_bulk_request,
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
        ])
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
