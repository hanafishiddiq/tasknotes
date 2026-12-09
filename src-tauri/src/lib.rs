use tasknotes_core::audit::OutsideChanges;
use tasknotes_core::bulk::{BulkRequest, PendingBulkRequest};
use tasknotes_core::calendar::TimeZone;
use tasknotes_core::links::{LinkPage, LinkedNote, LinkedTask, NoteLink};
use tasknotes_core::note_folders::{
    CreateNoteFolder, MoveNoteFolder, NoteFolder, NoteFolderPage, PlaceNoteFolder, RenameNoteFolder,
};
use tasknotes_core::notes::{
    CreateNote, MoveNote, Note, NotePage, NoteQuery, NoteScope, SetNotePinned, UpdateNote,
};
use tasknotes_core::pomodoro::{HistoryRange, PomodoroHistoryPage, PomodoroTotals};
use tasknotes_core::privacy::SetNoteExcludeFromAi;
use tasknotes_core::removed::{RemovedPage, SetRemoved};
use tasknotes_core::style::SetStyle;
use tasknotes_core::subtasks::{AddSubtask, MoveSubtask, Subtask, UpdateSubtask};
use tasknotes_core::task_images::{AddTaskImage, TaskImage};
use tasknotes_core::tasks::ShowTaskIn;
use tasknotes_core::tasks::{
    ChangeTask, CreateList, CreateSubList, CreateTask, DifficultyFilter, List, ListPage, MoveList,
    MoveTask, PlaceList, Priority, ProgressSequencePage, RecordProgress, RenameList, ReorderList,
    ReorderTask, SetListRemoved, SortMode, Task, TaskPage, TaskQuery, TaskStore, TaskView,
    UnfinishedCounts, UpdateTask, UpdateTaskDetails, ViewSort, WorkStatus,
};
use tauri::{Manager, State};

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
    store: State<'_, TaskStore>,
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
    store
        .query_tasks(&query, limit, cursor.as_deref())
        .map_err(|error| error.to_string())
}

/// How many Tasks match a view and its filters: what "Show Completed (N)" says.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn count_tasks(
    store: State<'_, TaskStore>,
    view: Option<TaskView>,
    text: Option<String>,
    status: Option<WorkStatus>,
    priority: Option<Priority>,
    difficulty: Option<DifficultyFilter>,
    wont_do: Option<bool>,
    tag: Option<String>,
) -> Result<i64, String> {
    let query = filtered_query(view, text, status, priority, difficulty, wont_do, tag);
    store.count_tasks(&query).map_err(|error| error.to_string())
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
    store: State<'_, TaskStore>,
    drafts: State<'_, draft_images::DraftImages>,
    input: CreateTask,
    list_id: Option<String>,
    draft_images: Option<Vec<String>>,
) -> Result<Task, String> {
    let keys = draft_images.unwrap_or_default();
    if keys.is_empty() {
        return store
            .create_task_in_list(input, list_id.as_deref())
            .map_err(|error| error.to_string());
    }
    // Images pasted into a new Task's notes (batch 5): written with the Task.
    let images = drafts.take(&keys).map_err(|error| error.to_string())?;
    let task = store
        .create_task_with_images(input, list_id.as_deref(), images)
        .map_err(|error| error.to_string())?;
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
fn update_task(store: State<'_, TaskStore>, input: UpdateTask) -> Result<Task, String> {
    store.update_task(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn change_task(store: State<'_, TaskStore>, input: ChangeTask) -> Result<Task, String> {
    store.change_task(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn record_progress(store: State<'_, TaskStore>, input: RecordProgress) -> Result<Task, String> {
    store
        .record_progress(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_progress_entries(
    store: State<'_, TaskStore>,
    task_id: String,
    limit: u32,
    before: Option<i64>,
) -> Result<ProgressSequencePage, String> {
    store
        .list_progress_entries_before(&task_id, limit, before)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_lists(
    store: State<'_, TaskStore>,
    limit: u32,
    cursor: Option<String>,
    include_removed: Option<bool>,
) -> Result<ListPage, String> {
    store
        .list_lists(limit, cursor.as_deref(), include_removed.unwrap_or(false))
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn create_list(store: State<'_, TaskStore>, input: CreateList) -> Result<List, String> {
    store.create_list(input).map_err(|error| error.to_string())
}

/// An empty List inside another, at the bottom there (ADR 0009): the row's
/// "New List inside", as `list create --parent` and MCP `list_create`.
#[tauri::command]
fn create_sub_list(store: State<'_, TaskStore>, input: CreateSubList) -> Result<List, String> {
    store
        .create_sub_list(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn rename_list(store: State<'_, TaskStore>, input: RenameList) -> Result<List, String> {
    store.rename_list(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn reorder_list(store: State<'_, TaskStore>, input: ReorderList) -> Result<List, String> {
    store.reorder_list(input).map_err(|error| error.to_string())
}

/// Puts a List, with the Lists inside it, under a parent and after a sibling
/// there, in one step: a sidebar drop (ADR 0009).
#[tauri::command]
fn place_list(store: State<'_, TaskStore>, input: PlaceList) -> Result<List, String> {
    store.place_list(input).map_err(|error| error.to_string())
}

/// Moves a List into another (at the bottom there) or to the top level.
#[tauri::command]
fn move_list(store: State<'_, TaskStore>, input: MoveList) -> Result<List, String> {
    store.move_list(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn set_list_style(store: State<'_, TaskStore>, input: SetStyle) -> Result<List, String> {
    store
        .set_list_style(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_note_folder_style(
    store: State<'_, TaskStore>,
    input: SetStyle,
) -> Result<NoteFolder, String> {
    store
        .set_note_folder_style(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_list_removed(store: State<'_, TaskStore>, input: SetListRemoved) -> Result<List, String> {
    store
        .set_list_removed(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn reorder_task(store: State<'_, TaskStore>, input: ReorderTask) -> Result<Task, String> {
    store.reorder_task(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn view_sorts(store: State<'_, TaskStore>) -> Result<Vec<ViewSort>, String> {
    store.view_sorts().map_err(|error| error.to_string())
}

#[tauri::command]
fn set_view_sort(store: State<'_, TaskStore>, input: ViewSort) -> Result<(), String> {
    store
        .set_view_sort(&input.view, input.sort)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn move_task(store: State<'_, TaskStore>, input: MoveTask) -> Result<Task, String> {
    store.move_task(input).map_err(|error| error.to_string())
}

/// Shows a Task in one more List (batch 4): the same Task in each.
#[tauri::command]
fn show_task_in(store: State<'_, TaskStore>, input: ShowTaskIn) -> Result<Task, String> {
    store.show_task_in(input).map_err(|error| error.to_string())
}

/// Takes a Task out of one List and leaves it in the others.
#[tauri::command]
fn hide_task_from(store: State<'_, TaskStore>, input: ShowTaskIn) -> Result<Task, String> {
    store
        .hide_task_from(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn update_task_details(
    store: State<'_, TaskStore>,
    input: UpdateTaskDetails,
) -> Result<Task, String> {
    store
        .update_task_details(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_notes(
    store: State<'_, TaskStore>,
    limit: u32,
    cursor: Option<String>,
    folder: Option<NoteScope>,
    text: Option<String>,
) -> Result<NotePage, String> {
    let query = NoteQuery {
        text: text.unwrap_or_default(),
        folder: folder.unwrap_or_default(),
    };
    store
        .query_notes(&query, limit, cursor.as_deref())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn get_note(store: State<'_, TaskStore>, id: String) -> Result<Option<Note>, String> {
    store.get_note(&id).map_err(|error| error.to_string())
}

#[tauri::command]
fn create_note(store: State<'_, TaskStore>, input: CreateNote) -> Result<Note, String> {
    store.create_note(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn move_note(store: State<'_, TaskStore>, input: MoveNote) -> Result<Note, String> {
    store.move_note(input).map_err(|error| error.to_string())
}

/// Exclude from AI: only this window, the person themself, can change it.
#[tauri::command]
fn set_note_exclude_from_ai(
    store: State<'_, TaskStore>,
    input: SetNoteExcludeFromAi,
) -> Result<Note, String> {
    store
        .set_note_exclude_from_ai(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_note_pinned(store: State<'_, TaskStore>, input: SetNotePinned) -> Result<Note, String> {
    store
        .set_note_pinned(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_note_folders(
    store: State<'_, TaskStore>,
    parent_id: Option<String>,
    limit: u32,
    cursor: Option<String>,
) -> Result<NoteFolderPage, String> {
    store
        .list_note_folders(parent_id.as_deref(), limit, cursor.as_deref())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn create_note_folder(
    store: State<'_, TaskStore>,
    input: CreateNoteFolder,
) -> Result<NoteFolder, String> {
    store
        .create_note_folder(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn rename_note_folder(
    store: State<'_, TaskStore>,
    input: RenameNoteFolder,
) -> Result<NoteFolder, String> {
    store
        .rename_note_folder(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn move_note_folder(
    store: State<'_, TaskStore>,
    input: MoveNoteFolder,
) -> Result<NoteFolder, String> {
    store
        .move_note_folder(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn place_note_folder(
    store: State<'_, TaskStore>,
    input: PlaceNoteFolder,
) -> Result<NoteFolder, String> {
    store
        .place_note_folder(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn update_note(store: State<'_, TaskStore>, input: UpdateNote) -> Result<Note, String> {
    store.update_note(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn link_note(
    store: State<'_, TaskStore>,
    task_id: String,
    note_id: String,
) -> Result<NoteLink, String> {
    store
        .link_note(&task_id, &note_id)
        .map_err(|error| error.to_string())
}

/// A Task's checklist (batch 4), in its order.
#[tauri::command]
fn list_subtasks(store: State<'_, TaskStore>, task_id: String) -> Result<Vec<Subtask>, String> {
    store
        .list_subtasks(&task_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn add_subtask(store: State<'_, TaskStore>, input: AddSubtask) -> Result<Subtask, String> {
    store.add_subtask(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn update_subtask(store: State<'_, TaskStore>, input: UpdateSubtask) -> Result<Subtask, String> {
    store
        .update_subtask(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn move_subtask(store: State<'_, TaskStore>, input: MoveSubtask) -> Result<Subtask, String> {
    store.move_subtask(input).map_err(|error| error.to_string())
}

#[tauri::command]
fn remove_subtask(
    store: State<'_, TaskStore>,
    id: String,
    expected_revision: i64,
) -> Result<Subtask, String> {
    store
        .remove_subtask(&id, expected_revision)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn restore_subtask(
    store: State<'_, TaskStore>,
    id: String,
    expected_revision: i64,
) -> Result<Subtask, String> {
    store
        .restore_subtask(&id, expected_revision)
        .map_err(|error| error.to_string())
}

/// Keeps an image pasted or dropped into a Task's notes (batch 4). The bytes
/// come as the raw request body, never as JSON numbers; the Task and the
/// image's type come in the `task-id` and `media-type` headers.
#[tauri::command]
fn add_task_image(
    store: State<'_, TaskStore>,
    request: tauri::ipc::Request<'_>,
) -> Result<TaskImage, String> {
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
    store
        .add_task_image(AddTaskImage {
            task_id: header("task-id")?,
            media_type: header("media-type")?,
            bytes: bytes.clone(),
        })
        .map_err(|error| error.to_string())
}

/// An image's bytes, raw, for the window to draw.
#[tauri::command]
fn read_task_image(
    store: State<'_, TaskStore>,
    id: String,
) -> Result<tauri::ipc::Response, String> {
    let (_, bytes) = store
        .read_task_image(&id)
        .map_err(|error| error.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn unlink_note(store: State<'_, TaskStore>, link_id: String) -> Result<NoteLink, String> {
    store
        .unlink_note(&link_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn restore_link(store: State<'_, TaskStore>, link_id: String) -> Result<NoteLink, String> {
    store
        .restore_link(&link_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_task_notes(
    store: State<'_, TaskStore>,
    task_id: String,
    limit: u32,
    cursor: Option<String>,
) -> Result<LinkPage<LinkedNote>, String> {
    store
        .list_task_notes(&task_id, limit, cursor.as_deref())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_note_tasks(
    store: State<'_, TaskStore>,
    note_id: String,
    limit: u32,
    cursor: Option<String>,
) -> Result<LinkPage<LinkedTask>, String> {
    store
        .list_note_tasks(&note_id, limit, cursor.as_deref())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_task_removed(store: State<'_, TaskStore>, input: SetRemoved) -> Result<Task, String> {
    store
        .set_task_removed(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_note_removed(store: State<'_, TaskStore>, input: SetRemoved) -> Result<Note, String> {
    store
        .set_note_removed(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_note_folder_removed(
    store: State<'_, TaskStore>,
    input: SetRemoved,
) -> Result<NoteFolder, String> {
    store
        .set_note_folder_removed(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_removed(
    store: State<'_, TaskStore>,
    text: String,
    limit: u32,
    cursor: Option<String>,
) -> Result<RemovedPage, String> {
    store
        .list_removed(&text, limit, cursor.as_deref())
        .map_err(|error| error.to_string())
}

/// Bulk Changes an AI interface asked for, waiting for the person (owner
/// decision A). Only this window approves or declines; the rules are the
/// core's.
#[tauri::command]
fn list_pending_bulk_requests(
    store: State<'_, TaskStore>,
) -> Result<Vec<PendingBulkRequest>, String> {
    store
        .pending_bulk_requests()
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn count_pending_bulk_requests(store: State<'_, TaskStore>) -> Result<i64, String> {
    store
        .count_pending_bulk_requests()
        .map_err(|error| error.to_string())
}

/// The whole Pomodoro daily history, newest day first, each session on the
/// clock it started on (one stored before schema v23 on this Mac's).
#[tauri::command]
fn pomodoro_history(
    store: State<'_, TaskStore>,
    limit: u32,
    cursor: Option<String>,
) -> Result<PomodoroHistoryPage, String> {
    let range = HistoryRange {
        from: None,
        to: None,
        zone: TimeZone::Local,
    };
    store
        .pomodoro_history(&range, limit, cursor.as_deref())
        .map_err(|error| error.to_string())
}

/// Every stored session, counted as the history's days are: the Pomodoro
/// page's all-time totals (batch 3, Q42).
#[tauri::command]
fn pomodoro_totals(store: State<'_, TaskStore>) -> Result<PomodoroTotals, String> {
    store.pomodoro_totals().map_err(|error| error.to_string())
}

/// The unfinished Tasks of All tasks, the Inbox and each List: the numbers
/// beside the sidebar's folders (batch 3, Ticket 05).
#[tauri::command]
fn unfinished_counts(store: State<'_, TaskStore>) -> Result<UnfinishedCounts, String> {
    store.unfinished_counts().map_err(|error| error.to_string())
}

#[tauri::command]
fn outside_changes(
    store: State<'_, TaskStore>,
    seen: Option<i64>,
) -> Result<OutsideChanges, String> {
    store
        .outside_changes(seen)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn approve_bulk_request(store: State<'_, TaskStore>, id: String) -> Result<BulkRequest, String> {
    store
        .approve_bulk_request(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn decline_bulk_request(store: State<'_, TaskStore>, id: String) -> Result<BulkRequest, String> {
    store
        .decline_bulk_request(&id)
        .map_err(|error| error.to_string())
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
            let store = TaskStore::open(&app_data_dir.join("tasknotes.db"))?;
            data::start_daily_backups(store.clone());
            app.manage(store);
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
            data::list_backups,
            data::create_backup,
            data::restore_backup,
            data::adopt_restored_data,
            data::export_data,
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
