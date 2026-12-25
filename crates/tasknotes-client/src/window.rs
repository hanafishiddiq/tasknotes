//! What the window asks of the core, by name: the one list the Mac app and
//! the website share, so a command can never be there on one and missing on
//! the other. Each reads the Device Copy, or makes a change on it that is
//! sent as a Pending Change. What only a desktop has (the menu bar, the
//! Pomodoro timer) and what goes to the Account online (sign-in, Agent Keys,
//! Snapshots) stays with each app.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tasknotes_core::notes::{NoteQuery, NoteScope};
use tasknotes_core::pomodoro::HistoryRange;
use tasknotes_core::task_images::{AddTaskImage, DraftImage};
use tasknotes_core::tasks::{
    CreateTask, DifficultyFilter, Priority, SortMode, TaskError, TaskQuery, TaskStore, TaskView,
    WorkStatus,
};

use crate::draft_images::DraftImages;
use crate::engine::Engine;

/// Changes named as the core names them. Their arguments are the core's,
/// either as they are or in `input`.
const CHANGES: &[&str] = &[
    "update_task",
    "change_task",
    "record_progress",
    "update_task_details",
    "move_task",
    "reorder_task",
    "show_task_in",
    "hide_task_from",
    "set_task_removed",
    "set_view_sort",
    "create_list",
    "create_sub_list",
    "rename_list",
    "reorder_list",
    "place_list",
    "move_list",
    "set_list_style",
    "set_list_removed",
    "create_note",
    "update_note",
    "move_note",
    "set_note_pinned",
    "set_note_exclude_from_ai",
    "set_note_removed",
    "create_note_folder",
    "rename_note_folder",
    "move_note_folder",
    "place_note_folder",
    "set_note_folder_style",
    "set_note_folder_removed",
    "link_note",
    "unlink_note",
    "restore_link",
    "add_subtask",
    "update_subtask",
    "move_subtask",
    "remove_subtask",
    "restore_subtask",
    "bring_back_overwritten",
    "dismiss_overwritten",
    "undismiss_overwritten",
    "approve_bulk_request",
    "decline_bulk_request",
];

/// Reads of the Device Copy.
const READS: &[&str] = &[
    "outside_changes",
    "list_tasks",
    "count_tasks",
    "unfinished_counts",
    "view_sorts",
    "list_progress_entries",
    "list_lists",
    "list_notes",
    "get_note",
    "list_note_folders",
    "list_overwritten",
    "count_overwritten",
    "list_subtasks",
    "list_task_notes",
    "list_note_tasks",
    "list_removed",
    "list_pending_bulk_requests",
    "count_pending_bulk_requests",
    "pomodoro_history",
    "pomodoro_totals",
];

/// Whether `command` makes a change, to be sent next.
pub fn is_change(command: &str) -> bool {
    CHANGES.contains(&command)
}

/// Whether [`call`] answers `command`.
pub fn is_shared(command: &str) -> bool {
    is_change(command) || READS.contains(&command)
}

/// The view and filters a Task list and its count share, so the two cannot
/// drift apart.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Filters {
    view: Option<TaskView>,
    text: Option<String>,
    status: Option<WorkStatus>,
    priority: Option<Priority>,
    /// A level's name, or "none" for only the Tasks with No Difficulty.
    difficulty: Option<DifficultyFilter>,
    /// true: only Won't Do Tasks; false: only the others.
    wont_do: Option<bool>,
    tag: Option<String>,
}

impl Filters {
    fn query(self) -> TaskQuery {
        TaskQuery {
            text: self.text.unwrap_or_default(),
            status: self.status,
            priority: self.priority,
            difficulty: self.difficulty,
            wont_do: self.wont_do,
            tag: self.tag,
            view: self.view.unwrap_or_default(),
            ..TaskQuery::default()
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListTasks {
    limit: u32,
    cursor: Option<String>,
    sort: Option<SortMode>,
    task_id: Option<String>,
    /// true: leave Completed Tasks out (the view's Hide Completed).
    hide_completed: Option<bool>,
}

#[derive(Deserialize)]
struct Page {
    limit: u32,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct ById {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfTask {
    task_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfNote {
    note_id: String,
}

fn args<T: DeserializeOwned>(command: &str, args: &Value) -> Result<T, String> {
    T::deserialize(args).map_err(|e| format!("{command} was asked with unreadable arguments: {e}"))
}

/// Runs the window's `command`, or `None` when it is not one of the shared
/// ones. A change is on the copy when this returns; send it next.
pub fn call(engine: &Engine, command: &str, input: &Value) -> Option<Result<Value, String>> {
    if is_change(command) {
        let given = input.get("input").unwrap_or(input).clone();
        return Some(engine.change(command, given).map_err(|e| e.to_string()));
    }
    if command == "outside_changes" {
        #[derive(Deserialize)]
        struct Asked {
            seen: Option<i64>,
        }
        return Some(
            args::<Asked>(command, input)
                .and_then(|asked| value(engine.outside_changes(asked.seen))),
        );
    }
    read(engine.store(), command, input).transpose()
}

fn value<T: serde::Serialize>(answer: Result<T, TaskError>) -> Result<Value, String> {
    serde_json::to_value(answer.map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// A read of the copy, or `None` when `command` is not one.
fn read(store: &TaskStore, command: &str, input: &Value) -> Result<Option<Value>, String> {
    let answer = match command {
        "list_tasks" => {
            let filters: Filters = args(command, input)?;
            let asked: ListTasks = args(command, input)?;
            let query = TaskQuery {
                sort: asked.sort.unwrap_or_default(),
                task_id: asked.task_id,
                hide_completed: asked.hide_completed.unwrap_or(false),
                ..filters.query()
            };
            value(store.query_tasks(&query, asked.limit, asked.cursor.as_deref()))
        }
        // How many Tasks match a view and its filters: what "Show Completed
        // (N)" says.
        "count_tasks" => {
            let filters: Filters = args(command, input)?;
            value(store.count_tasks(&filters.query()))
        }
        // The numbers beside the sidebar's folders.
        "unfinished_counts" => value(store.unfinished_counts()),
        "view_sorts" => value(store.view_sorts()),
        "list_progress_entries" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Asked {
                task_id: String,
                limit: u32,
                before: Option<i64>,
            }
            let asked: Asked = args(command, input)?;
            value(store.list_progress_entries_before(&asked.task_id, asked.limit, asked.before))
        }
        "list_lists" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Asked {
                include_removed: Option<bool>,
            }
            let page: Page = args(command, input)?;
            let asked: Asked = args(command, input)?;
            value(store.list_lists(
                page.limit,
                page.cursor.as_deref(),
                asked.include_removed.unwrap_or(false),
            ))
        }
        "list_notes" => {
            #[derive(Deserialize)]
            struct Asked {
                folder: Option<NoteScope>,
                text: Option<String>,
            }
            let page: Page = args(command, input)?;
            let asked: Asked = args(command, input)?;
            let query = NoteQuery {
                text: asked.text.unwrap_or_default(),
                folder: asked.folder.unwrap_or_default(),
            };
            value(store.query_notes(&query, page.limit, page.cursor.as_deref()))
        }
        "get_note" => value(store.get_note(&args::<ById>(command, input)?.id)),
        "list_note_folders" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Asked {
                parent_id: Option<String>,
            }
            let page: Page = args(command, input)?;
            let asked: Asked = args(command, input)?;
            value(store.list_note_folders(
                asked.parent_id.as_deref(),
                page.limit,
                page.cursor.as_deref(),
            ))
        }
        "list_overwritten" => {
            #[derive(Deserialize)]
            struct Asked {
                dismissed: bool,
            }
            value(store.list_overwritten(args::<Asked>(command, input)?.dismissed))
        }
        "count_overwritten" => value(store.count_overwritten()),
        "list_subtasks" => value(store.list_subtasks(&args::<OfTask>(command, input)?.task_id)),
        "list_task_notes" => {
            let (page, of): (Page, OfTask) = (args(command, input)?, args(command, input)?);
            value(store.list_task_notes(&of.task_id, page.limit, page.cursor.as_deref()))
        }
        "list_note_tasks" => {
            let (page, of): (Page, OfNote) = (args(command, input)?, args(command, input)?);
            value(store.list_note_tasks(&of.note_id, page.limit, page.cursor.as_deref()))
        }
        "list_removed" => {
            #[derive(Deserialize)]
            struct Asked {
                text: String,
            }
            let page: Page = args(command, input)?;
            let asked: Asked = args(command, input)?;
            value(store.list_removed(&asked.text, page.limit, page.cursor.as_deref()))
        }
        // Bulk Changes an AI interface asked for, waiting for the person.
        "list_pending_bulk_requests" => value(store.pending_bulk_requests()),
        "count_pending_bulk_requests" => value(store.count_pending_bulk_requests()),
        // The whole Pomodoro daily history, newest day first.
        "pomodoro_history" => {
            let page: Page = args(command, input)?;
            let range = HistoryRange {
                from: None,
                to: None,
            };
            value(store.pomodoro_history(&range, page.limit, page.cursor.as_deref()))
        }
        "pomodoro_totals" => value(store.pomodoro_totals()),
        _ => return Ok(None),
    };
    answer.map(Some)
}

/// `create_task`, with the images pasted into the new Task's notes (batch
/// 5): the Task, then each image the notes still show, under its own key.
/// Every image is checked before the Task is added, so a refused one leaves
/// nothing behind; after that each is a change of its own.
pub fn create_task(engine: &Engine, drafts: &DraftImages, input: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Asked {
        input: CreateTask,
        list_id: Option<String>,
        draft_images: Option<Vec<String>>,
    }
    let asked: Asked = args("create_task", input)?;
    let keys = asked.draft_images.unwrap_or_default();
    let images = drafts.take(&keys).map_err(|e| e.to_string())?;
    let images =
        DraftImage::shown_in(&asked.input.description, images).map_err(|e| e.to_string())?;
    let task = engine
        .change(
            "create_task",
            json!({
                "title": asked.input.title,
                "description": asked.input.description,
                "listId": asked.list_id,
            }),
        )
        .map_err(|e| e.to_string())?;
    let task_id = task["id"].as_str().unwrap_or_default().to_owned();
    for image in images {
        engine
            .add_image(
                &image.key,
                AddTaskImage {
                    task_id: task_id.clone(),
                    media_type: image.media_type,
                    bytes: image.bytes,
                },
            )
            .map_err(|e| e.to_string())?;
    }
    drafts.forget(&keys);
    Ok(task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_name_is_answered_and_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let copy = tasknotes_core::device_copy::DeviceCopy::open(
            &dir.path().join("copy.db"),
            "acct_synthetic",
        )
        .unwrap();
        let engine = Engine::new(copy, true, crate::engine::OFFLINE_GRACE, |_| {});
        // Unreadable arguments still say whether the name is one.
        for command in CHANGES.iter().chain(READS) {
            assert!(call(&engine, command, &Value::Null).is_some(), "{command}");
        }
        for command in ["pomodoro_state", "sign_in", "add_task_image", "nonsense"] {
            assert!(!is_shared(command));
            assert!(call(&engine, command, &Value::Null).is_none(), "{command}");
        }
    }

    /// Every change is a command of the core's, so none is refused only
    /// once the window asks for it.
    #[test]
    fn every_change_is_a_command_of_the_core() {
        for command in CHANGES {
            assert!(
                tasknotes_core::commands::COMMANDS.contains(command),
                "{command}"
            );
        }
    }
}
