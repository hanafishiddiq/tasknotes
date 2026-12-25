#[cfg(not(durable_object))]
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use crate::also_in::ShowTaskIn;
use crate::audit::{AuditAction, Interface};
pub use crate::custom_order::{ReorderTask, ViewSort};
pub use crate::organization::{
    CreateList, CreateSubList, List, ListPage, ListParent, MoveList, MoveTask, PatchTaskDetails,
    PlaceList, RenameList, ReorderList, SetListRemoved, TaskView, UpdateTaskDetails,
};
pub use crate::search::{TaskQuery, TaskScope, UnfinishedCounts};

/// One stable interface for desktop commands today and CLI/MCP adapters later.
#[derive(Debug, Clone)]
pub struct TaskStore {
    /// A file (native) or a Durable Object's storage (ADR 0015).
    db: crate::db::Database,
    interface: Interface,
    /// Set only while the desktop applies a Bulk Change an AI interface
    /// asked for: the person approved it, so changes are recorded under the
    /// desktop, but the AI's privacy rules still hold (`bulk`).
    requested_by: Option<Interface>,
    /// The Restore Epoch this store last saw (`backup` module). Shared by
    /// clones, so a restore made through one clone keeps the others usable.
    epoch: Arc<Mutex<String>>,
    /// The signed-in Account acting through this store, named in every
    /// Audit Entry it writes (batch 6). `None` on a file used without one.
    account: Option<Arc<str>>,
    /// The Agent Key an AI interface acts through (batch 6, ADR 0018),
    /// named in every Audit Entry it writes.
    agent_key: Option<Arc<str>>,
}

#[derive(Debug, Error)]
pub enum TaskError {
    #[error("List name cannot be empty or exceed 100 characters")]
    InvalidListName,
    #[error("A List with this name already exists here")]
    ListNameConflict,
    #[error("List not found")]
    ListNotFound,
    #[error("List has been removed; restore it before assigning Tasks")]
    ListRemoved,
    #[error("This List is already in the requested state")]
    ListUnchanged,
    #[error("List page size must be between 1 and 100")]
    InvalidListPage,
    #[error("Invalid List page cursor")]
    InvalidListCursor,
    #[error("Lists can be nested at most 5 levels deep")]
    ListTooDeep,
    #[error("A List can't be moved into itself or a List inside it")]
    ListCycle,
    #[error("Use at most 16 distinct Tags, each 1–40 characters without control characters")]
    InvalidTags,
    #[error("Deadline must be a real local calendar date in YYYY-MM-DD format")]
    InvalidDeadline,
    #[error("Task title cannot be empty")]
    EmptyTitle,
    #[error("Task title must be 200 characters or fewer")]
    TitleTooLong,
    #[error("Task description must be 20,000 characters or fewer")]
    DescriptionTooLong,
    #[error("Page size must be between 1 and 100")]
    InvalidPageSize,
    #[error("Invalid task page cursor")]
    InvalidCursor,
    #[error("Search can use at most 16 words")]
    TooManySearchWords,
    #[error("Task not found")]
    NotFound,
    #[error("Progress update must change a field or include a non-empty note")]
    EmptyProgressUpdate,
    #[error("Nothing to save: the Task already has these details")]
    TaskUnchanged,
    #[error("Next Step cannot exceed 4,000 characters")]
    NextStepTooLong,
    #[error("Progress note cannot exceed 10,000 characters")]
    ProgressNoteTooLong,
    #[error("History page size must be between 1 and 50")]
    InvalidHistoryPageSize,
    #[error("History cursor is invalid")]
    InvalidHistoryCursor,
    #[error("Task changes must specify status, priority, or progress")]
    EmptyChange,
    #[error("A partial edit must name at least one field to change")]
    EmptyPatch,
    #[error("Progress must be between 0 and 100")]
    InvalidProgress,
    #[error("Invalid work status/progress transition: {0}")]
    InvalidTransition(&'static str),
    #[error("This Task is in Removed; restore it before changing it")]
    TaskRemoved,
    #[error("This Task's List is in Removed; restore the List first")]
    TaskListRemoved,
    #[error("This Note is in Removed; restore it before changing it")]
    NoteRemoved,
    #[error("This folder, or a folder it is in, is in Removed; restore that folder first")]
    NoteFolderRemoved,
    #[error("Invalid Removed page cursor")]
    InvalidRemovedCursor,
    #[error("This item is already in the requested state")]
    RemovedUnchanged,
    #[error("Revision conflict: the Task has changed; reload before saving")]
    RevisionConflict,
    #[error("Note not found")]
    NoteNotFound,
    #[error("Note must be 200,000 characters or fewer")]
    NoteTooLong,
    #[error("Invalid Note page cursor")]
    InvalidNoteCursor,
    #[error("This Note changed elsewhere; your text was not saved over it")]
    NoteRevisionConflict,
    #[error("Folder name cannot be empty, contain control characters or exceed 100 characters")]
    InvalidNoteFolderName,
    #[error("A folder with this name already exists here")]
    NoteFolderNameConflict,
    #[error("Folder not found")]
    NoteFolderNotFound,
    #[error("Folders can be nested at most 5 levels deep")]
    NoteFolderTooDeep,
    #[error("A folder can't be moved into itself or one of its subfolders")]
    NoteFolderCycle,
    #[error("This folder changed elsewhere; reload before saving")]
    NoteFolderRevisionConflict,
    #[error("This folder is already there with this name")]
    NoteFolderUnchanged,
    #[error("Invalid folder page cursor")]
    InvalidNoteFolderCursor,
    #[error("This link was not found or is already unlinked")]
    LinkNotFound,
    #[error("Subtask not found")]
    SubtaskNotFound,
    #[error("This Overwritten Version was not found")]
    OverwrittenNotFound,
    #[error("A subtask needs some text")]
    EmptySubtask,
    #[error("A subtask must be 10,000 characters or fewer")]
    SubtaskTooLong,
    #[error("A Task holds at most 500 subtasks")]
    TooManySubtasks,
    #[error("This subtask already reads so")]
    SubtaskUnchanged,
    #[error("Images must be PNG, JPEG, GIF or WebP, up to 10 MB")]
    InvalidTaskImage,
    #[error("Image not found")]
    TaskImageNotFound,
    #[error("This image's bytes are kept outside the database")]
    TaskImageElsewhere,
    #[error("An Account id is 1–64 letters, digits, '-' or '_'")]
    InvalidAccountId,
    #[error("An Agent Key acts through the CLI or MCP and has a name of 1–60 characters")]
    InvalidAgentKey,
    #[error("A Snapshot can only be loaded into an Account that holds nothing yet")]
    AccountNotEmpty,
    #[error("This Snapshot is not one this version of Tasknotes can restore")]
    SnapshotNotUsable,
    #[error("This Task is in this List only; move it to Removed instead")]
    TaskInOneListOnly,
    #[error("Invalid Note Link page cursor")]
    InvalidLinkCursor,
    #[error("Invalid Audit Entry page cursor")]
    InvalidAuditCursor,
    #[error("Choose 1–100 distinct ids for a bulk change")]
    InvalidBulkSelection,
    /// One item of a bulk preview would be refused; `position` counts from 1.
    #[error("Item {position}: {error}")]
    BulkItemRefused {
        position: usize,
        error: Box<TaskError>,
    },
    #[error("Something in this request changed since it was made; nothing was changed. Ask again")]
    StalePreview,
    #[error("This request has expired; nothing was changed. Ask again")]
    PreviewExpired,
    /// Removing a List or Note Folder that holds anything, through an AI
    /// interface, waits for the person's approval (owner decision B). The
    /// message never says how much it holds.
    #[error(
        "Removing this needs the person's approval in Tasknotes; request it with a bulk preview"
    )]
    NeedsApproval,
    #[error("The sidebar changed while this was moving; reload and try again")]
    OrderAnchorChanged,
    #[error("The Tasks around this one changed while it was moving; reload and try again")]
    TaskOrderAnchorChanged,
    #[error("Custom Order belongs to one List: choose a List or Inbox")]
    CustomOrderNeedsOneList,
    #[error("Name at most one Task to place this one after or before")]
    InvalidTaskPlace,
    #[error("Unknown icon: choose one of Tasknotes' icon names (style options)")]
    InvalidStyleIcon,
    #[error("Unknown colour: choose one of Tasknotes' twelve colour names (style options)")]
    InvalidStyleColor,
    #[error(
        "Pomodoro lengths: focus 1–{focus} minutes, breaks 1–{breaks} minutes, a long break after 1–{sessions} sessions",
        focus = crate::pomodoro::MAX_FOCUS_MINUTES,
        breaks = crate::pomodoro::MAX_BREAK_MINUTES,
        sessions = crate::pomodoro::MAX_SESSIONS_BEFORE_LONG_BREAK
    )]
    InvalidPomodoroDurations,
    #[error("This Pomodoro Session cannot be stored: its times or outcome do not fit together")]
    InvalidPomodoroSession,
    #[error(
        "Pomodoro history dates must be real calendar dates written YYYY-MM-DD, the first on or before the last"
    )]
    InvalidPomodoroRange,
    #[error("Bulk Change request not found")]
    BulkRequestNotFound,
    #[error("This request has already been decided")]
    BulkRequestDecided,
    /// A refusal whose Audit Entry could not be written; see `audit_unrecorded`.
    #[error("{0}")]
    AuditUnrecorded(Box<TaskError>),
    #[error("This AI interface has not been authorized for Tasknotes data")]
    NotAuthorized,
    #[error("Only the person, in the Tasknotes window, can change this")]
    DesktopOnly,
    #[error(
        "Tasknotes data was restored from a backup since this was opened; reload Tasknotes to continue"
    )]
    DatabaseRestored,
    #[error("This command cannot run: {0}")]
    InvalidCommand(String),
    #[error("That feed position does not exist")]
    InvalidFeedPosition,
    #[error("Unknown time zone: use an IANA name such as Asia/Jakarta")]
    InvalidTimeZone,
    #[error("This database's time zone {0:?} is not known to this version of Tasknotes")]
    StoredTimeZoneUnknown(String),
    #[error("The settings changed elsewhere; reload before saving")]
    SettingsRevisionConflict,
    #[error("Backup not found")]
    BackupNotFound,
    #[error("This backup cannot be restored: {0}. Your current data was not changed")]
    InvalidBackup(&'static str),
    #[error(
        "Another Tasknotes window or command kept writing; the restore was not applied. Try again"
    )]
    RestoreBusy,
    #[error("Tasknotes data is being restored from a backup; try again in a moment")]
    RestoreInProgress,
    #[error("Restore is only available in the Tasknotes window or the tasknotes command")]
    RestoreNotAllowed,
    #[error("Only the person, in the Tasknotes window, can include Notes marked Exclude from AI")]
    PrivateExportDesktopOnly,
    #[error("Something already exists at the export destination; choose a new name")]
    ExportDestinationExists,
    #[error("The export destination needs a file or folder name")]
    InvalidExportDestination,
    #[error("Unsupported database schema version {0}; refusing to modify a newer database")]
    UnsupportedSchema(i64),
    #[error("Unable to open local storage: {0}")]
    Io(#[from] std::io::Error),
    #[error("Local storage failed: {0}")]
    Sqlite(#[from] crate::db::Error),
    #[error("System clock is unavailable")]
    Clock,
}

impl TaskError {
    /// True when this is a refusal the core meant to record as an Audit
    /// Entry but could not, even after waiting out the busy timeout. The
    /// refusal itself (code and message) is unchanged.
    pub fn audit_unrecorded(&self) -> bool {
        matches!(self, Self::AuditUnrecorded(_))
    }

    /// A stable identifier every adapter (CLI, MCP) reports for this error.
    /// Messages may be reworded; codes only change with the schema version.
    pub fn code(&self) -> &'static str {
        use TaskError::*;
        match self {
            InvalidListName
            | InvalidTags
            | InvalidDeadline
            | EmptyTitle
            | TitleTooLong
            | DescriptionTooLong
            | InvalidPageSize
            | InvalidListPage
            | TooManySearchWords
            | NextStepTooLong
            | ProgressNoteTooLong
            | InvalidHistoryPageSize
            | EmptyChange
            | EmptyPatch
            | EmptyProgressUpdate
            | InvalidProgress
            | NoteTooLong
            | InvalidNoteFolderName
            | NoteFolderTooDeep
            | NoteFolderCycle
            | ListTooDeep
            | ListCycle
            | InvalidStyleIcon
            | InvalidStyleColor
            | CustomOrderNeedsOneList
            | InvalidTaskPlace
            | InvalidBulkSelection
            | InvalidPomodoroDurations
            | InvalidPomodoroSession
            | InvalidPomodoroRange
            | EmptySubtask
            | SubtaskTooLong
            | TooManySubtasks
            | InvalidTaskImage
            | TaskInOneListOnly => "invalid_input",
            InvalidCursor
            | InvalidHistoryCursor
            | InvalidRemovedCursor
            | InvalidNoteCursor
            | InvalidNoteFolderCursor
            | InvalidLinkCursor
            | InvalidAuditCursor
            | InvalidListCursor => "invalid_cursor",
            NotFound | ListNotFound | NoteNotFound | NoteFolderNotFound | LinkNotFound
            | SubtaskNotFound | TaskImageNotFound | BulkRequestNotFound | OverwrittenNotFound => {
                "not_found"
            }
            TaskImageElsewhere => "image_elsewhere",
            AccountNotEmpty => "account_not_empty",
            InvalidAccountId | InvalidAgentKey => "invalid_input",
            SnapshotNotUsable => "snapshot_not_usable",
            RevisionConflict
            | NoteRevisionConflict
            | NoteFolderRevisionConflict
            | OrderAnchorChanged
            | TaskOrderAnchorChanged => "revision_conflict",
            TaskRemoved | TaskListRemoved | ListRemoved | NoteRemoved | NoteFolderRemoved => {
                "removed"
            }
            ListNameConflict | NoteFolderNameConflict => "name_conflict",
            InvalidTransition(_) => "invalid_transition",
            TaskUnchanged | ListUnchanged | RemovedUnchanged | NoteFolderUnchanged
            | SubtaskUnchanged | BulkRequestDecided => "unchanged",
            AuditUnrecorded(refusal) => refusal.code(),
            BulkItemRefused { error, .. } => error.code(),
            StalePreview | PreviewExpired => "stale_preview",
            NeedsApproval => "needs_approval",
            NotAuthorized => "not_trusted",
            DesktopOnly | RestoreNotAllowed | PrivateExportDesktopOnly => "desktop_only",
            DatabaseRestored => "database_restored",
            InvalidCommand(_) => "invalid_input",
            InvalidFeedPosition => "invalid_cursor",
            InvalidTimeZone => "invalid_input",
            StoredTimeZoneUnknown(_) => "unsupported_schema",
            SettingsRevisionConflict => "revision_conflict",
            BackupNotFound => "not_found",
            InvalidBackup(_) => "invalid_backup",
            ExportDestinationExists | InvalidExportDestination => "invalid_input",
            RestoreBusy | RestoreInProgress => "storage_unavailable",
            UnsupportedSchema(_) => "unsupported_schema",
            Io(_) | Sqlite(_) | Clock => "storage_unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkStatus {
    Ready,
    InProgress,
    Completed,
}

impl WorkStatus {
    /// Every status, in display order of the names; their serde names are the
    /// ones every interface reads and writes.
    pub const ALL: [Self; 3] = [Self::Ready, Self::InProgress, Self::Completed];

    pub(crate) fn from_sql(value: &str) -> Option<Self> {
        match value {
            "ready" => Some(Self::Ready),
            "in_progress" => Some(Self::InProgress),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }

    pub(crate) fn rank(self) -> i64 {
        match self {
            Self::InProgress => 0,
            Self::Ready => 1,
            Self::Completed => 2,
        }
    }

    pub(crate) fn as_sql(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    VeryLow,
    Low,
    Medium,
    High,
    VeryHigh,
}

impl Priority {
    /// Every priority, lowest first.
    pub const ALL: [Self; 5] = [
        Self::VeryLow,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::VeryHigh,
    ];

    fn from_sql(value: &str) -> Option<Self> {
        match value {
            "very_low" => Some(Self::VeryLow),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "very_high" => Some(Self::VeryHigh),
            _ => None,
        }
    }

    pub(crate) fn rank(self) -> i64 {
        match self {
            Self::VeryLow => 1,
            Self::Low => 2,
            Self::Medium => 3,
            Self::High => 4,
            Self::VeryHigh => 5,
        }
    }

    pub(crate) fn as_sql(self) -> &'static str {
        match self {
            Self::VeryLow => "very_low",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::VeryHigh => "very_high",
        }
    }
}

/// An optional estimate of how hard a Task is (GLOSSARY: Difficulty). A Task
/// without one has No Difficulty, stored as NULL and sent as `null`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    VeryEasy,
    Easy,
    Medium,
    Hard,
    VeryHard,
}

impl Difficulty {
    /// Every Difficulty, easiest first.
    pub const ALL: [Self; 5] = [
        Self::VeryEasy,
        Self::Easy,
        Self::Medium,
        Self::Hard,
        Self::VeryHard,
    ];

    fn from_sql(value: &str) -> Option<Self> {
        match value {
            "very_easy" => Some(Self::VeryEasy),
            "easy" => Some(Self::Easy),
            "medium" => Some(Self::Medium),
            "hard" => Some(Self::Hard),
            "very_hard" => Some(Self::VeryHard),
            _ => None,
        }
    }

    /// Very Hard ranks highest; No Difficulty ranks 0, below Very Easy.
    pub(crate) fn rank(difficulty: Option<Self>) -> i64 {
        match difficulty {
            None => 0,
            Some(Self::VeryEasy) => 1,
            Some(Self::Easy) => 2,
            Some(Self::Medium) => 3,
            Some(Self::Hard) => 4,
            Some(Self::VeryHard) => 5,
        }
    }

    pub(crate) fn as_sql(self) -> &'static str {
        match self {
            Self::VeryEasy => "very_easy",
            Self::Easy => "easy",
            Self::Medium => "medium",
            Self::Hard => "hard",
            Self::VeryHard => "very_hard",
        }
    }
}

/// What a Task query keeps by Difficulty: one level, or only the Tasks with
/// No Difficulty. Sent as a level's name or `none`; leaving the filter out
/// (Any Difficulty) keeps every Task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DifficultyFilter {
    Is(Difficulty),
    NoDifficulty,
}

impl DifficultyFilter {
    /// Every filter: the levels easiest first, then `none`.
    pub const ALL: [Self; 6] = [
        Self::Is(Difficulty::VeryEasy),
        Self::Is(Difficulty::Easy),
        Self::Is(Difficulty::Medium),
        Self::Is(Difficulty::Hard),
        Self::Is(Difficulty::VeryHard),
        Self::NoDifficulty,
    ];

    pub(crate) fn as_name(self) -> &'static str {
        match self {
            Self::Is(difficulty) => difficulty.as_sql(),
            Self::NoDifficulty => "none",
        }
    }
}

impl Serialize for DifficultyFilter {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_name())
    }
}

impl<'de> Deserialize<'de> for DifficultyFilter {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Self::ALL
            .into_iter()
            .find(|filter| filter.as_name() == name)
            .ok_or_else(|| {
                serde::de::Error::unknown_variant(
                    &name,
                    &["very_easy", "easy", "medium", "hard", "very_hard", "none"],
                )
            })
    }
}

/// Tells a field that is absent (`None`, keep) from one that is `null`
/// (`Some(None)`, clear) in a change. Use it as
/// `#[serde(default, deserialize_with = "present")]`.
pub fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    pub description: String,
    pub status: WorkStatus,
    pub priority: Priority,
    pub difficulty: Option<Difficulty>,
    pub progress: u8,
    /// A Completed Task set aside rather than finished (ADR 0008): it keeps
    /// the progress it had. Always false unless `status` is Completed.
    #[serde(default)]
    pub wont_do: bool,
    /// While Won't Do, the work status the Task had before it was set aside
    /// (Ready or In Progress): reopening returns it there (ADR 0006).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wont_do_from: Option<WorkStatus>,
    /// While Completed (finished or Won't Do), the work status the Task had
    /// before it was completed: reopening returns it there (owner decision
    /// Q48, ADR 0006). Read from the Progress Entry that completed it, never
    /// stored; `None` for a Task completed before Progress Entries existed,
    /// which counts as started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_from: Option<WorkStatus>,
    pub next_step: String,
    pub list_id: Option<String>,
    pub due_date: Option<String>,
    pub tags: Vec<String>,
    pub revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// In Removed (ADR-0002): a disposition beside the work status, never a deletion.
    pub removed: bool,
    /// How many of the Task's checklist items are done, of how many
    /// (batch 4): shown as "2/5". Read by `hydrate`, never stored.
    #[serde(default)]
    pub subtasks_done: u32,
    #[serde(default)]
    pub subtasks_total: u32,
    /// The Lists it is also shown in besides its own (batch 4), oldest
    /// first; the same Task in each. Read by `hydrate`.
    #[serde(default)]
    pub also_in: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTask {
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTask {
    pub id: String,
    pub title: String,
    pub description: String,
    pub expected_revision: i64,
}

/// A partial title/description edit: `None` keeps the current value. The
/// AI adapters (CLI, MCP) use it so neither re-implements the merge.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchTask {
    pub id: String,
    pub expected_revision: i64,
    pub title: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    #[default]
    Priority,
    Newest,
    /// Very Hard first, No Difficulty last, within each work-status group.
    Difficulty,
    /// The person's Custom Order of one List (ADR 0010); only for a query
    /// of one List or Inbox.
    Custom,
}

impl SortMode {
    pub const ALL: [Self; 4] = [Self::Priority, Self::Newest, Self::Difficulty, Self::Custom];

    pub(crate) fn as_cursor(self) -> &'static str {
        match self {
            Self::Priority => "priority",
            Self::Newest => "newest",
            Self::Difficulty => "difficulty",
            Self::Custom => "custom",
        }
    }

    pub(crate) fn from_sql(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|sort| sort.as_cursor() == value)
    }
}

/// `ChangeTask { id, expected_revision, status: Some(..), ..Default::default() }`
/// leaves every other field as it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeTask {
    pub id: String,
    pub expected_revision: i64,
    pub status: Option<WorkStatus>,
    pub priority: Option<Priority>,
    pub progress: Option<u8>,
    /// `None` keeps the Difficulty, `Some(None)` clears it.
    #[serde(default, deserialize_with = "present")]
    pub difficulty: Option<Option<Difficulty>>,
    /// `Some(true)` marks the Task Won't Do (Completed, keeping its
    /// progress); `Some(false)` clears it and reopens the Task by the usual
    /// progress rules; `None` keeps it unless the status or progress changes.
    pub wont_do: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordProgress {
    pub id: String,
    pub expected_revision: i64,
    pub status: Option<WorkStatus>,
    pub progress: Option<u8>,
    /// None leaves the field intact. Some("") explicitly clears the field.
    pub next_step: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEntry {
    pub sequence: i64,
    pub id: String,
    pub task_id: String,
    pub previous_status: WorkStatus,
    pub status: WorkStatus,
    pub previous_progress: u8,
    pub progress: u8,
    /// Whether the Task was Won't Do before and after this entry.
    pub previous_wont_do: bool,
    pub wont_do: bool,
    pub note: String,
    pub next_step: String,
    pub created_at: i64,
}

/// A page of Progress Entries with an opaque cursor, for the AI-facing
/// adapters (CLI, MCP): they hand `next_cursor` back unchanged.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressHistoryPage {
    pub items: Vec<ProgressEntry>,
    pub next_cursor: Option<String>,
}

/// The desktop window's page shape: the cursor is the raw sequence number of
/// the last entry shown. Kept so the window's wire format is unchanged.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressSequencePage {
    pub items: Vec<ProgressEntry>,
    pub next_cursor: Option<i64>,
}

const HISTORY_CURSOR_PREFIX: &str = "h1|";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPage {
    pub items: Vec<Task>,
    pub next_cursor: Option<String>,
}

fn read_task_with_tags(conn: &Connection, id: &str) -> Result<Option<Task>, TaskError> {
    let sql = format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1");
    let mut task = conn.query_row(&sql, params![id], read_task).optional()?;
    if let Some(ref mut item) = task {
        hydrate(conn, std::slice::from_mut(item))?;
    }
    Ok(task)
}

/// Fills in what a Task's row does not hold: its Tags and, while it is
/// Completed, the work status it was completed from.
pub(crate) fn hydrate(conn: &Connection, tasks: &mut [Task]) -> Result<(), TaskError> {
    crate::organization::hydrate_tags(conn, tasks)?;
    crate::subtasks::hydrate_counts(conn, tasks)?;
    crate::also_in::hydrate_also_in(conn, tasks)?;
    for task in tasks.iter_mut() {
        task.completed_from = completed_from(conn, task)?;
    }
    Ok(())
}

/// The work status a Completed Task had before it was completed (Q48). While
/// it is Won't Do that is `wont_do_from`. Otherwise it is the status before
/// the latest Progress Entry that came from outside Completed: every status
/// change writes one, so while the Task stays Completed that entry is the one
/// that completed it, whatever notes or a real completion came after. A Task
/// completed before Progress Entries existed (schema v3) has none: `None`.
fn completed_from(conn: &Connection, task: &Task) -> Result<Option<WorkStatus>, TaskError> {
    if task.status != WorkStatus::Completed {
        return Ok(None);
    }
    if task.wont_do_from.is_some() {
        return Ok(task.wont_do_from);
    }
    let mut stmt = conn.prepare_cached(
        "SELECT previous_status, status FROM progress_entries
         WHERE task_id = ?1 AND previous_status <> 'completed'
         ORDER BY sequence DESC LIMIT 1",
    )?;
    let entry = stmt
        .query_row(params![task.id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?;
    Ok(entry
        .filter(|(_, status)| status == WorkStatus::Completed.as_sql())
        .and_then(|(previous, _)| WorkStatus::from_sql(&previous)))
}

/// The checks a status, priority, progress or Next Step change needs before
/// any data is read (also made by bulk status changes); returns the trimmed
/// progress note.
pub(crate) fn checked_change(
    input: &ChangeTask,
    next_step: Option<&str>,
    note: Option<String>,
) -> Result<String, TaskError> {
    let note = note.unwrap_or_default();
    if note.chars().count() > 10_000 {
        return Err(TaskError::ProgressNoteTooLong);
    }
    let note = note.trim().to_owned();
    if next_step.is_some_and(|value| value.chars().count() > 4_000) {
        return Err(TaskError::NextStepTooLong);
    }
    if input.status.is_none()
        && input.priority.is_none()
        && input.difficulty.is_none()
        && input.wont_do.is_none()
        && input.progress.is_none()
        && next_step.is_none()
        && note.is_empty()
    {
        return Err(TaskError::EmptyProgressUpdate);
    }
    if input.progress.is_some_and(|progress| progress > 100) {
        return Err(TaskError::InvalidProgress);
    }
    Ok(note)
}

pub(crate) fn current_millis() -> Result<i64, TaskError> {
    // `SystemTime::now` panics on wasm32; a Durable Object has `Date.now()`.
    #[cfg(target_arch = "wasm32")]
    return Ok(js_sys::Date::now() as i64);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| TaskError::Clock)?
            .as_millis();
        i64::try_from(millis).map_err(|_| TaskError::Clock)
    }
}

pub(crate) fn validated_text(
    title: &str,
    description: &str,
) -> Result<(String, String), TaskError> {
    let clean_title = title.trim();
    if clean_title.is_empty() {
        return Err(TaskError::EmptyTitle);
    }
    if clean_title.chars().count() > 200 {
        return Err(TaskError::TitleTooLong);
    }
    if description.chars().count() > 20_000 {
        return Err(TaskError::DescriptionTooLong);
    }
    Ok((clean_title.to_owned(), description.to_owned()))
}

/// Where a change leaves a Task's work: its status and progress, and, while
/// it is Won't Do, the work status it had before it was set aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WorkState {
    status: WorkStatus,
    progress: u8,
    /// `Some` exactly while the Task is Won't Do: Ready or In Progress.
    wont_do_from: Option<WorkStatus>,
}

/// The work a change leads to, under the transition rules every interface
/// shares. Won't Do (ADR 0008) is a resolution of a Completed Task that keeps
/// its progress. Reopening it, by progress or clearing it, treats the Task as
/// the one it was before it was set aside (`wont_do_from`): a started Task
/// stays In Progress even at 0% (ADR 0006). A normal Complete (100%) clears
/// it. A finished Task is reopened the same way, as the one it was before it
/// was completed (`completed_from`, Q48). Choosing Ready outright is always
/// allowed and keeps the progress (ADR 0006 addendum, 2026-11-18).
fn next_work_state(
    before: &Task,
    input: &ChangeTask,
    previous_incomplete: u8,
) -> Result<WorkState, TaskError> {
    let wont_do_from = before.wont_do_from;
    if input.wont_do == Some(true) {
        if input.progress.is_some()
            || input
                .status
                .is_some_and(|status| status != WorkStatus::Completed)
        {
            return Err(TaskError::InvalidTransition(
                "Won't Do is Completed and keeps the Task's progress; give no other status or progress",
            ));
        }
        if before.status == WorkStatus::Completed && !before.wont_do {
            return Err(TaskError::InvalidTransition(
                "A finished Task cannot be Won't Do; reopen it first",
            ));
        }
        return Ok(WorkState {
            status: WorkStatus::Completed,
            progress: before.progress,
            wont_do_from: Some(wont_do_from.unwrap_or(before.status)),
        });
    }
    // The status the usual rules see: a Completed Task, set aside or
    // finished, is the Task it was before; without history, it has started.
    let lifecycle = wont_do_from
        .or(before.completed_from)
        .unwrap_or(before.status);
    if input.wont_do == Some(false)
        && before.wont_do
        && input.status.is_none()
        && input.progress.is_none()
    {
        return Ok(WorkState {
            status: lifecycle,
            progress: before.progress,
            wont_do_from: None,
        });
    }

    let mut next_status = before.status;
    let mut next_progress = before.progress;
    if let Some(progress) = input.progress {
        next_progress = progress;
        next_status = if progress == 100 {
            WorkStatus::Completed
        } else if progress == 0 && lifecycle == WorkStatus::Ready {
            WorkStatus::Ready
        } else {
            WorkStatus::InProgress
        };
    }
    if let Some(status) = input.status {
        match status {
            WorkStatus::Ready => {
                // The person may set any Task back to Ready (2026-11-18), and
                // it keeps its progress: a finished Task the incomplete
                // progress it had, as when it is reopened In Progress.
                if next_progress == 100 && input.progress.is_some() {
                    return Err(TaskError::InvalidTransition(
                        "Ready cannot have 100% completion",
                    ));
                }
                if before.status == WorkStatus::Completed
                    && !before.wont_do
                    && input.progress.is_none()
                {
                    next_progress = previous_incomplete;
                }
                next_status = WorkStatus::Ready;
            }
            WorkStatus::InProgress => {
                if next_progress == 100 && input.progress.is_some() {
                    return Err(TaskError::InvalidTransition(
                        "In Progress cannot have 100% completion",
                    ));
                }
                if before.status == WorkStatus::Completed && input.progress.is_none() {
                    next_progress = previous_incomplete;
                }
                next_status = WorkStatus::InProgress;
            }
            WorkStatus::Completed => {
                if input.progress.is_some_and(|progress| progress != 100) {
                    return Err(TaskError::InvalidTransition(
                        "Completed requires progress of 100%",
                    ));
                }
                next_status = WorkStatus::Completed;
                next_progress = 100;
            }
        }
    }
    let still_set_aside = next_status == WorkStatus::Completed && next_progress < 100;
    Ok(WorkState {
        status: next_status,
        progress: next_progress,
        wont_do_from: wont_do_from.filter(|_| still_set_aside),
    })
}

pub(crate) fn invalid_db_text(index: usize, value: String) -> crate::db::Error {
    crate::db::Error::FromValueFailure {
        index,
        message: format!("Unknown database value {value}"),
    }
}

pub(crate) fn read_task(row: &Row<'_>) -> crate::db::Result<Task> {
    let status: String = row.get(3)?;
    let priority: String = row.get(4)?;
    let difficulty: Option<String> = row.get(DIFFICULTY_COLUMN)?;
    let wont_do_from: Option<String> = row.get(WONT_DO_FROM_COLUMN)?;
    Ok(Task {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        status: WorkStatus::from_sql(&status).ok_or_else(|| invalid_db_text(3, status))?,
        priority: Priority::from_sql(&priority).ok_or_else(|| invalid_db_text(4, priority))?,
        difficulty: difficulty
            .map(|value| {
                Difficulty::from_sql(&value)
                    .ok_or_else(|| invalid_db_text(DIFFICULTY_COLUMN, value))
            })
            .transpose()?,
        progress: row.get(5)?,
        wont_do: row.get(WONT_DO_COLUMN)?,
        wont_do_from: wont_do_from
            .map(|value| {
                WorkStatus::from_sql(&value)
                    .ok_or_else(|| invalid_db_text(WONT_DO_FROM_COLUMN, value))
            })
            .transpose()?,
        // Not a column: `hydrate` reads it from the Progress Entries.
        completed_from: None,
        next_step: row.get(9)?,
        list_id: row.get(10)?,
        due_date: row.get(11)?,
        tags: Vec::new(),
        revision: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        removed: row.get::<_, Option<i64>>(12)?.is_some(),
        // Not columns: `hydrate` counts them.
        subtasks_done: 0,
        subtasks_total: 0,
        also_in: Vec::new(),
    })
}

pub(crate) const COLUMNS: &str = "id, title, description, status, priority, progress, revision, created_at, updated_at, next_step, list_id, due_date, removed_at, difficulty, wont_do, wont_do_from";
/// Where `difficulty` sits in `COLUMNS`, for `read_task`.
const DIFFICULTY_COLUMN: usize = 13;
/// Where `wont_do` sits in `COLUMNS`, for `read_task`.
const WONT_DO_COLUMN: usize = 14;
/// Where `wont_do_from` sits in `COLUMNS`, for `read_task`.
const WONT_DO_FROM_COLUMN: usize = 15;
/// How many columns `COLUMNS` selects: the index of the first column a query
/// adds after `{COLUMNS}`.
pub(crate) const COLUMN_COUNT: usize = 16;

/// The database schema this core reads and writes.
pub const SCHEMA_VERSION: i64 = 35;

/// How long a write waits for another process (the CLI, MCP) holding the database lock.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(not(target_arch = "wasm32"))]
/// Every connection the core opens: it waits out another process holding
/// the database lock for up to `BUSY_TIMEOUT`.
pub(crate) fn open_connection(path: &Path) -> Result<Connection, TaskError> {
    let connection = Connection::open(path)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    Ok(connection)
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn database_version(connection: &Connection) -> Result<i64, TaskError> {
    Ok(crate::db::schema_version(connection)?)
}

/// How long a process waits for another's upgrade before saying so. Longer than
/// the upgrade of 60,000 records takes, and a stopped process can hold the lock.
#[cfg(not(target_arch = "wasm32"))]
const UPGRADE_WAIT: Duration = Duration::from_secs(30);

/// Held for one upgrade; the operating system releases it even if the process dies.
#[cfg(not(target_arch = "wasm32"))]
fn lock_upgrades(database: &Path, wait: Duration) -> Result<std::fs::File, TaskError> {
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(database.with_extension("upgrade.lock"))?;
    let deadline = std::time::Instant::now() + wait;
    while let Err(std::fs::TryLockError::WouldBlock) = lock.try_lock() {
        if std::time::Instant::now() >= deadline {
            return Err(TaskError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "another Tasknotes process is upgrading this database; try again when it has finished",
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(lock)
}

/// Transactional, forward-only migrations to `SCHEMA_VERSION`. Used on
/// launch, on a restore's staging copy and for the reference schema a
/// restored backup is compared with.
pub(crate) fn migrate(connection: &mut Connection) -> Result<(), TaskError> {
    migrate_to(connection, SCHEMA_VERSION)
}

/// The migrations up to `target` and no further: how an older Snapshot's
/// schema is built again before its rows load (batch 6, Ticket 08).
pub(crate) fn migrate_to(connection: &mut Connection, target: i64) -> Result<(), TaskError> {
    let version = database_version(connection)?;
    if version > SCHEMA_VERSION {
        return Err(TaskError::UnsupportedSchema(version));
    }

    connection.enable_foreign_keys()?;
    #[cfg(not(target_arch = "wasm32"))]
    connection.use_wal()?;
    // The browser's file system has no shared memory for a WAL.
    #[cfg(browser)]
    connection.use_rollback_journal()?;
    if version < 2 && 2 <= target {
        let migration = connection.transaction()?;
        if version == 0 {
            migration.execute_batch(
                "CREATE TABLE IF NOT EXISTS tasks (
                    id TEXT PRIMARY KEY NOT NULL,
                    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
                    description TEXT NOT NULL DEFAULT '',
                    status TEXT NOT NULL DEFAULT 'ready'
                        CHECK (status IN ('ready', 'in_progress', 'completed')),
                    priority TEXT NOT NULL DEFAULT 'medium'
                        CHECK (priority IN ('very_low', 'low', 'medium', 'high', 'very_high')),
                    progress INTEGER NOT NULL DEFAULT 0 CHECK (progress BETWEEN 0 AND 100),
                    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision >= 1),
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS tasks_created_order
                  ON tasks(created_at DESC, id DESC);
                PRAGMA user_version = 1;",
            )?;
        }
        migration.execute_batch(
            "ALTER TABLE tasks ADD COLUMN previous_incomplete_progress
                 INTEGER NOT NULL DEFAULT 0 CHECK (previous_incomplete_progress BETWEEN 0 AND 99);
                 UPDATE tasks SET previous_incomplete_progress = progress
                   WHERE status = 'in_progress' AND progress BETWEEN 0 AND 99;
                 CREATE INDEX IF NOT EXISTS tasks_status_priority_order ON tasks (
                     CASE status WHEN 'in_progress' THEN 0 WHEN 'ready' THEN 1 ELSE 2 END ASC,
                     CASE priority WHEN 'very_high' THEN 5 WHEN 'high' THEN 4
                       WHEN 'medium' THEN 3 WHEN 'low' THEN 2 ELSE 1 END DESC,
                     created_at DESC, id DESC
                 );
                 CREATE INDEX IF NOT EXISTS tasks_status_newest_order ON tasks (
                     CASE status WHEN 'in_progress' THEN 0 WHEN 'ready' THEN 1 ELSE 2 END ASC,
                     created_at DESC, id DESC
                 );
                 PRAGMA user_version = 2;",
        )?;
        migration.commit()?;
    }
    if version < 3 && 3 <= target {
        let migration = connection.transaction()?;
        migration.execute_batch(
                "ALTER TABLE tasks ADD COLUMN next_step TEXT NOT NULL DEFAULT '';
                 CREATE TABLE progress_entries (
                    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
                    id TEXT NOT NULL UNIQUE,
                    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE RESTRICT,
                    previous_status TEXT NOT NULL CHECK(previous_status IN ('ready', 'in_progress', 'completed')),
                    status TEXT NOT NULL CHECK(status IN ('ready', 'in_progress', 'completed')),
                    previous_progress INTEGER NOT NULL CHECK(previous_progress BETWEEN 0 AND 100),
                    progress INTEGER NOT NULL CHECK(progress BETWEEN 0 AND 100),
                    note TEXT NOT NULL DEFAULT '',
                    next_step TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL
                 );
                 CREATE INDEX progress_entries_task_sequence ON progress_entries(task_id, sequence DESC);
                 PRAGMA user_version = 3;",
            )?;
        migration.commit()?;
    }
    if version < 4 && 4 <= target {
        let migration = connection.transaction()?;
        migration.execute_batch(
            "CREATE TABLE lists (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL CHECK(length(trim(name)) BETWEEN 1 AND 100),
                    revision INTEGER NOT NULL CHECK(revision >= 1),
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL,
                    removed_at INTEGER
                 );
                 CREATE UNIQUE INDEX lists_active_name ON lists(name COLLATE NOCASE)
                   WHERE removed_at IS NULL;
                 CREATE INDEX lists_created_order ON lists(created_at DESC, id DESC);
                 ALTER TABLE tasks ADD COLUMN list_id TEXT REFERENCES lists(id) ON DELETE RESTRICT;
                 ALTER TABLE tasks ADD COLUMN due_date TEXT
                   CHECK(due_date IS NULL OR length(due_date) = 10);
                 CREATE INDEX tasks_list_created ON tasks(list_id, created_at DESC, id DESC);
                 CREATE TABLE tags (
                    name TEXT PRIMARY KEY COLLATE NOCASE NOT NULL
                      CHECK(length(trim(name)) BETWEEN 1 AND 40),
                    fold TEXT NOT NULL UNIQUE
                 );
                 CREATE TABLE task_tags (
                    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE RESTRICT,
                    tag_name TEXT NOT NULL REFERENCES tags(name) ON DELETE RESTRICT,
                    PRIMARY KEY(task_id, tag_name)
                 );
                 CREATE INDEX task_tags_tag_name ON task_tags(tag_name, task_id);
                 PRAGMA user_version = 4;",
        )?;
        migration.commit()?;
    }
    if version < 5 && 5 <= target {
        let migration = connection.transaction()?;
        crate::search::migrate_v5(&migration)?;
        migration.commit()?;
    }
    if version < 6 && 6 <= target {
        let migration = connection.transaction()?;
        crate::notes::migrate_v6(&migration)?;
        migration.commit()?;
    }
    if version < 7 && 7 <= target {
        let migration = connection.transaction()?;
        crate::links::migrate_v7(&migration)?;
        migration.commit()?;
    }
    if version < 8 && 8 <= target {
        let migration = connection.transaction()?;
        crate::note_folders::migrate_v8(&migration)?;
        crate::notes::migrate_v8(&migration)?;
        crate::organization::refold_tags(&migration)?;
        migration.execute_batch("PRAGMA user_version = 8;")?;
        migration.commit()?;
    }
    if version < 9 && 9 <= target {
        let migration = connection.transaction()?;
        crate::removed::migrate_v9(&migration)?;
        migration.commit()?;
    }
    if version < 10 && 10 <= target {
        let migration = connection.transaction()?;
        crate::audit::migrate_v10(&migration)?;
        migration.commit()?;
    }
    if version < 11 && 11 <= target {
        let migration = connection.transaction()?;
        crate::privacy::migrate_v11(&migration)?;
        migration.commit()?;
    }
    if version < 12 && 12 <= target {
        let migration = connection.transaction()?;
        crate::privacy::migrate_v12(&migration)?;
        migration.commit()?;
    }
    if version < 13 && 13 <= target {
        let migration = connection.transaction()?;
        crate::backup::migrate_v13(&migration)?;
        migration.commit()?;
    }
    if version < 14 && 14 <= target {
        let migration = connection.transaction()?;
        crate::bulk::migrate_v14(&migration)?;
        migration.commit()?;
    }
    if version < 15 && 15 <= target {
        let migration = connection.transaction()?;
        crate::backup::migrate_v15(&migration)?;
        migration.commit()?;
    }
    if version < 16 && 16 <= target {
        let migration = connection.transaction()?;
        crate::manual_order::migrate_v16(&migration)?;
        migration.commit()?;
    }
    if version < 17 && 17 <= target {
        let migration = connection.transaction()?;
        migrate_v17(&migration)?;
        migration.commit()?;
    }
    if version < 18 && 18 <= target {
        let migration = connection.transaction()?;
        migrate_v18(&migration)?;
        migration.commit()?;
    }
    if version < 19 && 19 <= target {
        let migration = connection.transaction()?;
        crate::style::migrate_v19(&migration)?;
        migration.commit()?;
    }
    if version < 20 && 20 <= target {
        let migration = connection.transaction()?;
        crate::custom_order::migrate_v20(&migration)?;
        migration.commit()?;
    }
    if version < 21 && 21 <= target {
        let migration = connection.transaction()?;
        crate::organization::migrate_v21(&migration)?;
        migration.commit()?;
    }
    if version < 22 && 22 <= target {
        let migration = connection.transaction()?;
        crate::pomodoro::migrate_v22(&migration)?;
        migration.commit()?;
    }
    if version < 23 && 23 <= target {
        let migration = connection.transaction()?;
        crate::pomodoro::migrate_v23(&migration)?;
        migration.commit()?;
    }
    if version < 24 && 24 <= target {
        let migration = connection.transaction()?;
        crate::pomodoro::migrate_v24(&migration)?;
        migration.commit()?;
    }
    if version < 25 && 25 <= target {
        let migration = connection.transaction()?;
        crate::subtasks::migrate_v25(&migration)?;
        migration.commit()?;
    }
    if version < 26 && 26 <= target {
        let migration = connection.transaction()?;
        crate::task_images::migrate_v26(&migration)?;
        migration.commit()?;
    }
    if version < 27 && 27 <= target {
        let migration = connection.transaction()?;
        crate::also_in::migrate_v27(&migration)?;
        migration.commit()?;
    }
    if version < 28 && 28 <= target {
        let migration = connection.transaction()?;
        crate::search::migrate_v28(&migration)?;
        migration.commit()?;
    }
    if version < 29 && 29 <= target {
        let migration = connection.transaction()?;
        migrate_v29(&migration)?;
        migration.commit()?;
    }
    if version < 30 && 30 <= target {
        let migration = connection.transaction()?;
        crate::commands::migrate_v30(&migration)?;
        migration.commit()?;
    }
    if version < 31 && 31 <= target {
        let migration = connection.transaction()?;
        crate::account_settings::migrate_v31(&migration)?;
        migration.commit()?;
    }
    if version < 32 && 32 <= target {
        let migration = connection.transaction()?;
        crate::task_images::migrate_v32(&migration)?;
        migration.commit()?;
    }
    if version < 33 && 33 <= target {
        let migration = connection.transaction()?;
        crate::audit::migrate_v33(&migration)?;
        migration.commit()?;
    }
    if version < 34 && 34 <= target {
        let migration = connection.transaction()?;
        crate::audit::migrate_v34(&migration)?;
        migration.commit()?;
    }
    if version < 35 && 35 <= target {
        let migration = connection.transaction()?;
        crate::overwritten::migrate_v35(&migration)?;
        migration.commit()?;
    }
    Ok(())
}

/// Schema v29 (batch 6, ADR 0015): the version moves into `schema_meta`,
/// because a Durable Object refuses `PRAGMA user_version`. Files keep
/// `user_version` in step, so an older Tasknotes still refuses a newer file.
/// No row of the user's data changes.
fn migrate_v29(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(crate::db::SCHEMA_META_SQL)?;
    migration.execute("INSERT INTO schema_meta (id, version) VALUES (1, 29)", ())?;
    crate::db::set_schema_version(migration, 29)?;
    Ok(())
}

/// Schema v18: Won't Do (ADR 0008), a resolution of a Completed Task. No
/// existing Task or Progress Entry is Won't Do; the CHECKs keep the flag on
/// Completed Tasks only, whoever writes the file. `wont_do_from` is the work
/// status a Won't Do Task had before it was set aside (Ready or In Progress),
/// where reopening returns it; it is set exactly while the Task is Won't Do.
fn migrate_v18(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(
        "ALTER TABLE tasks ADD COLUMN wont_do INTEGER NOT NULL DEFAULT 0
             CHECK (wont_do IN (0, 1) AND (wont_do = 0 OR status = 'completed'));
         ALTER TABLE tasks ADD COLUMN wont_do_from TEXT
             CHECK ((wont_do = 0 AND wont_do_from IS NULL)
                    OR (wont_do = 1 AND wont_do_from IS NOT NULL
                        AND wont_do_from IN ('ready', 'in_progress')));
         ALTER TABLE progress_entries ADD COLUMN previous_wont_do INTEGER NOT NULL DEFAULT 0
             CHECK (previous_wont_do IN (0, 1));
         ALTER TABLE progress_entries ADD COLUMN wont_do INTEGER NOT NULL DEFAULT 0
             CHECK (wont_do IN (0, 1));
         PRAGMA user_version = 18;",
    )?;
    Ok(())
}

/// Schema v17: an optional Difficulty. Every existing Task has No Difficulty
/// (NULL); the index serves the Difficulty sort as the v2 one serves Priority.
fn migrate_v17(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(
        "ALTER TABLE tasks ADD COLUMN difficulty TEXT CHECK (difficulty IS NULL
             OR difficulty IN ('very_easy', 'easy', 'medium', 'hard', 'very_hard'));
         CREATE INDEX tasks_status_difficulty_order ON tasks (
             CASE status WHEN 'in_progress' THEN 0 WHEN 'ready' THEN 1 ELSE 2 END ASC,
             CASE difficulty WHEN 'very_hard' THEN 5 WHEN 'hard' THEN 4 WHEN 'medium' THEN 3
               WHEN 'easy' THEN 2 WHEN 'very_easy' THEN 1 ELSE 0 END DESC,
             created_at DESC, id DESC
         );
         PRAGMA user_version = 17;",
    )?;
    Ok(())
}

impl TaskStore {
    /// Opens an on-disk database for the desktop interface and applies transactional, forward-only migrations.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: &Path) -> Result<Self, TaskError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }

        let mut connection = open_connection(path)?;
        // Several processes may open the same older or new database at once.
        // One upgrades it while the others wait, then find it done; migrate
        // reads the version again under the lock.
        let _one_upgrade_at_a_time = if database_version(&connection)? < SCHEMA_VERSION {
            Some(lock_upgrades(path, UPGRADE_WAIT)?)
        } else {
            None
        };
        migrate(&mut connection)?;
        let epoch = crate::backup::settled_epoch(path, &connection)?;
        Ok(Self {
            db: crate::db::Database::at(path),
            interface: Interface::Desktop,
            requested_by: None,
            epoch: Arc::new(Mutex::new(epoch)),
            account: None,
            agent_key: None,
        })
    }

    /// The database of one Account: its Durable Object's `ctx.storage`
    /// (ADR 0015). Brings the schema up to date in one transaction, so a
    /// stopped upgrade leaves the database as it was.
    #[cfg(durable_object)]
    pub fn on_durable_object(
        storage: wasm_bindgen::JsValue,
        interface: Interface,
    ) -> Result<Self, TaskError> {
        let db = crate::db::Database::from_storage(storage);
        let mut connection = db.connect()?;
        db.boundary(|| migrate(&mut connection))?;
        let epoch = crate::backup::read_epoch(&connection)?;
        Ok(Self {
            db,
            interface,
            requested_by: None,
            epoch: Arc::new(Mutex::new(epoch)),
            account: None,
            agent_key: None,
        })
    }

    /// Opens the website's database at `path`, a name in the browser's own
    /// file system or in memory, and brings its schema up to date.
    #[cfg(browser)]
    pub fn open(path: &Path) -> Result<Self, TaskError> {
        // Migrated on a connection of its own, closed before the shared one
        // opens: the file system takes one at a time.
        let epoch = {
            let mut connection = Connection::open(path)?;
            migrate(&mut connection)?;
            crate::backup::read_epoch(&connection)?
        };
        Ok(Self {
            db: crate::db::Database::at(path),
            interface: Interface::Web,
            requested_by: None,
            epoch: Arc::new(Mutex::new(epoch)),
            account: None,
            agent_key: None,
        })
    }

    /// Opens the database for one official interface; its changes are
    /// recorded in Audit Entries under that interface.
    #[cfg(not(durable_object))]
    pub fn open_as(path: &Path, interface: Interface) -> Result<Self, TaskError> {
        Ok(Self {
            interface,
            ..Self::open(path)?
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn db(&self) -> &crate::db::Database {
        &self.db
    }

    pub fn interface(&self) -> Interface {
        self.interface
    }

    /// This store, acting for the signed-in Account `id`: every Audit Entry
    /// it writes names it. The Worker sets it from the sign-in.
    pub fn acting_account(self, id: &str) -> Result<Self, TaskError> {
        let valid = (1..=64).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !valid {
            return Err(TaskError::InvalidAccountId);
        }
        Ok(Self {
            account: Some(id.into()),
            ..self
        })
    }

    /// The Account acting through this store, if one signed in.
    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    /// This AI store, acting through the Agent Key named `name`: every
    /// Audit Entry it writes names it. The person's own windows use none.
    pub fn acting_key(self, name: &str) -> Result<Self, TaskError> {
        let valid = !self.interface.is_persons_own()
            && (1..=60).contains(&name.chars().count())
            && !name.chars().any(char::is_control);
        if !valid {
            return Err(TaskError::InvalidAgentKey);
        }
        Ok(Self {
            agent_key: Some(name.into()),
            ..self
        })
    }

    /// The Agent Key acting through this store, if any.
    pub fn agent_key(&self) -> Option<&str> {
        self.agent_key.as_deref()
    }

    /// The AI interface whose approved Bulk Change this store is applying.
    pub(crate) fn requested_by(&self) -> Option<Interface> {
        self.requested_by
    }

    /// This desktop store, applying what `requester` asked for.
    pub(crate) fn acting_for(&self, requester: Interface) -> Self {
        Self {
            requested_by: (!requester.is_persons_own()).then_some(requester),
            ..self.clone()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn path(&self) -> &Path {
        self.db.path()
    }

    /// A connection for one operation. Refuses with `DatabaseRestored` when
    /// the data was restored from a backup after this store was opened.
    /// It is read-only (`query_only`) until `begin_write` opens a checked
    /// write transaction on it, so no write can skip the Restore Epoch.
    pub(crate) fn connect(&self) -> Result<crate::db::Conn, TaskError> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(pinned) = self.db.pinned() {
            // A command's own connection, already in its write transaction.
            self.require_current_epoch(&pinned)?;
            return Ok(pinned);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let connection = open_connection(self.path())?;
        #[cfg(durable_object)]
        let connection = self.db.connect()?;
        #[cfg(browser)]
        let connection = {
            let shared = self.db.shared()?;
            if shared.in_transaction() {
                // Inside a write already: what it wrote is seen, and its
                // own writes go on.
                self.require_current_epoch(&shared)?;
                return Ok(shared);
            }
            shared
        };
        connection.enable_foreign_keys()?;
        connection.set_query_only(true)?;
        self.require_current_epoch(&connection)?;
        #[cfg(browser)]
        return Ok(connection);
        #[cfg(not(browser))]
        Ok(connection.into())
    }

    /// Every write transaction starts here: it takes the write lock first
    /// and then checks the Restore Epoch under that lock, so a restore can
    /// never slip in between the check and the write. A stale store's
    /// connection stays read-only. What this guarantees: a write on a
    /// `connect()` connection that never went through `begin_write` fails.
    /// What it does not: once a `begin_write` transaction has ended, its
    /// connection stays writable; the core drops each connection at the end
    /// of the operation and does not write on it again.
    #[cfg(not(durable_object))]
    pub(crate) fn begin_write<'c>(
        &self,
        conn: &'c Connection,
    ) -> Result<Transaction<'c>, TaskError> {
        // Taking the write lock is itself a write to a `query_only`
        // connection. If it fails, the caller returns the error and drops
        // the connection.
        conn.set_query_only(false)?;
        let tx = conn.transaction_with_behavior(crate::db::TransactionBehavior::Immediate)?;
        if let Err(stale) = self.require_current_epoch(&tx) {
            tx.set_query_only(true)?;
            return Err(stale);
        }
        Ok(tx)
    }

    /// Runs one write: `body` in a checked write transaction (`begin_write`)
    /// that commits when it succeeds and rolls back when it fails. Every
    /// change goes through here, because a Durable Object can only run a
    /// transaction around a closure (`transactionSync`).
    pub(crate) fn write<T>(
        &self,
        body: impl FnOnce(&Transaction) -> Result<T, TaskError>,
    ) -> Result<T, TaskError> {
        let conn = self.connect()?;
        self.write_on(&conn, body)
    }

    /// Runs `body` in a checked write transaction and always rolls it back:
    /// what a change would do, without doing it (a Bulk Change's preview).
    pub(crate) fn rehearse<T>(
        &self,
        body: impl FnOnce(&Transaction) -> Result<T, TaskError>,
    ) -> Result<T, TaskError> {
        let conn = self.connect()?;
        #[cfg(durable_object)]
        return conn.rehearse_transaction(|tx| {
            self.require_current_epoch(tx)?;
            body(tx)
        });
        #[cfg(not(durable_object))]
        {
            let tx = self.begin_write(&conn)?;
            let value = body(&tx);
            tx.rollback()?;
            value
        }
    }

    /// As `write`, on a connection the caller already holds.
    pub(crate) fn write_on<T>(
        &self,
        conn: &Connection,
        body: impl FnOnce(&Transaction) -> Result<T, TaskError>,
    ) -> Result<T, TaskError> {
        #[cfg(durable_object)]
        return conn.write_transaction(|tx| {
            self.require_current_epoch(tx)?;
            body(tx)
        });
        #[cfg(not(durable_object))]
        {
            let tx = self.begin_write(conn)?;
            let value = body(&tx)?;
            tx.commit()?;
            Ok(value)
        }
    }

    fn require_current_epoch(&self, conn: &Connection) -> Result<(), TaskError> {
        let current = crate::backup::read_epoch(conn)?;
        if current == *self.epoch() {
            Ok(())
        } else {
            Err(TaskError::DatabaseRestored)
        }
    }

    /// The Restore Epoch this store last saw: it changes when the data is
    /// restored from a backup. For an adapter whose calls outlive one store.
    pub fn restore_epoch(&self) -> String {
        self.epoch().clone()
    }

    /// The rule for a client that outlives one store (an MCP server, an
    /// Agent Key): its first call after a Restore is refused with
    /// `DatabaseRestored`, so it reads again before a stale revision can
    /// land, and then it carries on. `seen` is the Restore Epoch the client
    /// last saw and is brought up to date here; a client never seen before
    /// is not refused.
    pub fn check_restore_epoch(&self, seen: &mut Option<String>) -> Result<(), TaskError> {
        let current = self.restore_epoch();
        let restored = seen.as_ref().is_some_and(|last| *last != current);
        *seen = Some(current);
        if restored {
            Err(TaskError::DatabaseRestored)
        } else {
            Ok(())
        }
    }

    pub(crate) fn epoch(&self) -> std::sync::MutexGuard<'_, String> {
        // The guarded value is a plain string, so a poisoned lock is still sound.
        self.epoch
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Accept the data as it is now, after a restore made elsewhere. The
    /// caller must drop everything it read before (the desktop reloads its
    /// window), or stale revisions could be written over the restored data.
    /// While a restore is under way it is refused with `RestoreInProgress`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn adopt_restored_data(&self) -> Result<(), TaskError> {
        let connection = open_connection(self.path())?;
        *self.epoch() = crate::backup::settled_epoch(self.path(), &connection)?;
        Ok(())
    }

    pub fn create_task(&self, input: CreateTask) -> Result<Task, TaskError> {
        self.create_task_in_list(input, None)
    }

    /// A Task goes to Inbox when list_id is absent, or directly to an active List.
    pub fn create_task_in_list(
        &self,
        input: CreateTask,
        list_id: Option<&str>,
    ) -> Result<Task, TaskError> {
        let (title, description) = validated_text(&input.title, &input.description)?;
        let now = current_millis()?;
        self.write(|tx| {
            let task = self.insert_new_task(tx, title, description, list_id, now)?;
            Ok(task)
        })
    }

    /// Writes a new Ready Task, at the top of its List or Inbox, with its audit
    /// entry, inside the caller's transaction. The text is already validated.
    pub(crate) fn insert_new_task(
        &self,
        tx: &Transaction,
        title: String,
        description: String,
        list_id: Option<&str>,
        now: i64,
    ) -> Result<Task, TaskError> {
        if let Some(id) = list_id {
            crate::organization::require_active_list(tx, id)?;
        }
        let position = crate::custom_order::top(tx, list_id)?;
        let task = Task {
            id: crate::ids::new_id(),
            title,
            description,
            status: WorkStatus::Ready,
            priority: Priority::Medium,
            difficulty: None,
            progress: 0,
            wont_do: false,
            wont_do_from: None,
            completed_from: None,
            next_step: String::new(),
            list_id: list_id.map(str::to_owned),
            due_date: None,
            tags: Vec::new(),
            revision: 1,
            created_at: now,
            updated_at: now,
            removed: false,
            subtasks_done: 0,
            subtasks_total: 0,
            also_in: Vec::new(),
        };
        tx.execute(
            "INSERT INTO tasks
             (id, title, description, status, priority, progress, revision, created_at,
              updated_at, next_step, list_id, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                task.id,
                task.title,
                task.description,
                task.status.as_sql(),
                task.priority.as_sql(),
                task.progress,
                task.revision,
                task.created_at,
                task.updated_at,
                task.next_step,
                task.list_id,
                position,
            ],
        )?;
        self.audit_applied(tx, AuditAction::TaskCreate, &task.id, task.revision)?;
        Ok(task)
    }

    pub fn get_task(&self, id: &str) -> Result<Option<Task>, TaskError> {
        read_task_with_tags(&*self.connect()?, id)
    }

    /// The Task inside the caller's transaction, or `NotFound`.
    pub(crate) fn get_task_in(&self, conn: &Connection, id: &str) -> Result<Task, TaskError> {
        read_task_with_tags(conn, id)?.ok_or(TaskError::NotFound)
    }

    pub fn update_task(&self, input: UpdateTask) -> Result<Task, TaskError> {
        self.audited(AuditAction::TaskUpdate, input, |input| {
            self.update_task_inner(input)
        })
    }

    fn update_task_inner(&self, input: UpdateTask) -> Result<Task, TaskError> {
        let (title, description) = validated_text(&input.title, &input.description)?;
        let now = current_millis()?;
        self.write(|tx| {
            crate::removed::require_writable_task(tx, &input.id)?;
            let sql = format!(
                "UPDATE tasks SET title = ?1, description = ?2,
                  revision = revision + 1, updated_at = max(updated_at + 1, ?5)
                 WHERE id = ?3 AND revision = ?4 RETURNING {COLUMNS}"
            );
            let mut task = tx
                .query_row(
                    &sql,
                    params![title, description, input.id, input.expected_revision, now],
                    read_task,
                )
                .optional()?
                .ok_or(TaskError::RevisionConflict)?;
            hydrate(tx, std::slice::from_mut(&mut task))?;
            self.audit_applied(tx, AuditAction::TaskUpdate, &task.id, task.revision)?;
            Ok(task)
        })
    }

    /// Edit only the named fields. The merge reads the current Task, but the
    /// write still checks the caller's revision, so a stale caller is refused
    /// rather than merged onto someone else's change.
    pub fn patch_task(&self, patch: PatchTask) -> Result<Task, TaskError> {
        if patch.title.is_none() && patch.description.is_none() {
            return Err(TaskError::EmptyPatch);
        }
        let current = self.get_task(&patch.id)?.ok_or(TaskError::NotFound)?;
        self.update_task(UpdateTask {
            id: patch.id,
            title: patch.title.unwrap_or(current.title),
            description: patch.description.unwrap_or(current.description),
            expected_revision: patch.expected_revision,
        })
    }

    /// Applies a status, priority, Difficulty or percentage change atomically under the same
    /// optimistic revision rules used by ordinary Task editing.
    ///
    /// An in-progress Task does not become Ready when its percentage drops to
    /// zero; only choosing Ready moves it there, keeping its progress.
    pub fn change_task(&self, input: ChangeTask) -> Result<Task, TaskError> {
        self.audited(AuditAction::TaskChange, input, |input| {
            self.apply_task_change(AuditAction::TaskChange, input, None, None)
        })
    }

    /// Record a dated update to a Task's progress and/or Next Step; a note can
    /// stand alone so the user can log work without changing the percentage.
    pub fn record_progress(&self, input: RecordProgress) -> Result<Task, TaskError> {
        self.audited(AuditAction::TaskProgress, input, |input| {
            self.record_progress_inner(input)
        })
    }

    fn record_progress_inner(&self, input: RecordProgress) -> Result<Task, TaskError> {
        self.apply_task_change(
            AuditAction::TaskProgress,
            ChangeTask {
                id: input.id,
                expected_revision: input.expected_revision,
                status: input.status,
                progress: input.progress,
                ..Default::default()
            },
            input.next_step,
            input.note,
        )
    }

    fn apply_task_change(
        &self,
        action: AuditAction,
        input: ChangeTask,
        next_step: Option<String>,
        note: Option<String>,
    ) -> Result<Task, TaskError> {
        let note = checked_change(&input, next_step.as_deref(), note)?;
        self.write(|tx| self.apply_task_change_in(tx, action, input, next_step, note))
    }

    /// The change inside the caller's write transaction (also used by bulk
    /// changes), after the checks that need no data; the caller commits.
    pub(crate) fn apply_task_change_in(
        &self,
        transaction: &crate::db::Transaction,
        action: AuditAction,
        input: ChangeTask,
        next_step: Option<String>,
        note: String,
    ) -> Result<Task, TaskError> {
        let sql =
            format!("SELECT {COLUMNS}, previous_incomplete_progress FROM tasks WHERE id = ?1");
        let current = transaction
            .query_row(&sql, params![input.id], |row| {
                Ok((read_task(row)?, row.get::<_, u8>(COLUMN_COUNT)?))
            })
            .optional()?;
        let (mut before, mut previous_incomplete) = current.ok_or(TaskError::NotFound)?;
        crate::removed::require_writable_task(transaction, &before.id)?;
        if before.revision != input.expected_revision {
            return Err(TaskError::RevisionConflict);
        }
        // Read under the revision just checked, so it is the completion this
        // change reopens, never one made since.
        before.completed_from = completed_from(transaction, &before)?;

        let next = next_work_state(&before, &input, previous_incomplete)?;
        let (next_status, next_progress) = (next.status, next.progress);
        let next_wont_do = next.wont_do_from.is_some();
        if next_progress < 100 {
            previous_incomplete = next_progress;
        }
        let next_priority = input.priority.unwrap_or(before.priority);
        let next_difficulty = input.difficulty.unwrap_or(before.difficulty);
        let new_next_step = next_step
            .map(|value| value.trim().to_owned())
            .unwrap_or_else(|| before.next_step.clone());
        let substantive = next_status != before.status
            || next_progress != before.progress
            || next_wont_do != before.wont_do
            || new_next_step != before.next_step
            || !note.is_empty();
        if !substantive && next_priority == before.priority && next_difficulty == before.difficulty
        {
            return Err(TaskError::EmptyProgressUpdate);
        }
        let now = current_millis()?;
        let sql = format!(
            "UPDATE tasks SET
                status = ?1, priority = ?2, progress = ?3,
                previous_incomplete_progress = ?4,
                next_step = ?5,
                difficulty = ?9,
                wont_do = ?10,
                wont_do_from = ?11,
                revision = revision + 1,
                updated_at = max(updated_at + 1, ?6)
             WHERE id = ?7 AND revision = ?8
             RETURNING {COLUMNS}"
        );
        let updated = transaction.query_row(
            &sql,
            params![
                next_status.as_sql(),
                next_priority.as_sql(),
                next_progress,
                previous_incomplete,
                new_next_step,
                now,
                input.id,
                input.expected_revision,
                next_difficulty.map(Difficulty::as_sql),
                next_wont_do,
                next.wont_do_from.map(WorkStatus::as_sql)
            ],
            read_task,
        )?;
        if substantive {
            transaction.execute(
                "INSERT INTO progress_entries
                  (id, task_id, previous_status, status, previous_progress, progress,
                   note, next_step, created_at, previous_wont_do, wont_do)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    crate::ids::new_id(),
                    updated.id,
                    before.status.as_sql(),
                    updated.status.as_sql(),
                    before.progress,
                    updated.progress,
                    note,
                    updated.next_step,
                    updated.updated_at,
                    before.wont_do,
                    updated.wont_do
                ],
            )?;
        }
        self.audit_applied(transaction, action, &updated.id, updated.revision)?;
        let mut updated = updated;
        hydrate(transaction, std::slice::from_mut(&mut updated))?;
        Ok(updated)
    }

    /// Recent Progress Entries newest first, in pages of 1–50 with an opaque
    /// cursor that only the core reads.
    pub fn list_progress_entries(
        &self,
        task_id: &str,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<ProgressHistoryPage, TaskError> {
        let before = cursor
            .map(|raw| {
                raw.strip_prefix(HISTORY_CURSOR_PREFIX)
                    .and_then(|n| n.parse::<i64>().ok())
                    .filter(|n| *n > 0)
                    .ok_or(TaskError::InvalidHistoryCursor)
            })
            .transpose()?;
        let page = self.list_progress_entries_before(task_id, limit, before)?;
        Ok(ProgressHistoryPage {
            items: page.items,
            next_cursor: page
                .next_cursor
                .map(|n| format!("{HISTORY_CURSOR_PREFIX}{n}")),
        })
    }

    /// Recent Progress Entries in reverse write order, for the desktop window.
    /// The sequence is an append-only cursor, so entries written in the same
    /// millisecond do not reorder or disappear when moving between pages.
    pub fn list_progress_entries_before(
        &self,
        task_id: &str,
        limit: u32,
        before: Option<i64>,
    ) -> Result<ProgressSequencePage, TaskError> {
        if !(1..=50).contains(&limit) {
            return Err(TaskError::InvalidHistoryPageSize);
        }
        if before.is_some_and(|cursor| cursor <= 0) {
            return Err(TaskError::InvalidHistoryCursor);
        }
        let conn = self.connect()?;
        if !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
            params![task_id],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(TaskError::NotFound);
        }
        let mut statement = conn.prepare(
            "SELECT sequence, id, task_id, previous_status, status,
                    previous_progress, progress, note, next_step, created_at,
                    previous_wont_do, wont_do
             FROM progress_entries
             WHERE task_id = ?1 AND (?2 IS NULL OR sequence < ?2)
             ORDER BY sequence DESC LIMIT ?3",
        )?;
        let mut rows = statement.query(params![task_id, before, i64::from(limit) + 1])?;
        let mut items = Vec::with_capacity(limit as usize + 1);
        while let Some(row) = rows.next()? {
            let prev: String = row.get(3)?;
            let next: String = row.get(4)?;
            items.push(ProgressEntry {
                sequence: row.get(0)?,
                id: row.get(1)?,
                task_id: row.get(2)?,
                previous_status: WorkStatus::from_sql(&prev)
                    .ok_or_else(|| invalid_db_text(3, prev))?,
                status: WorkStatus::from_sql(&next).ok_or_else(|| invalid_db_text(4, next))?,
                previous_progress: row.get(5)?,
                progress: row.get(6)?,
                note: row.get(7)?,
                next_step: row.get(8)?,
                created_at: row.get(9)?,
                previous_wont_do: row.get(10)?,
                wont_do: row.get(11)?,
            });
        }
        let next_cursor = if items.len() > limit as usize {
            items.pop();
            items.last().map(|entry| entry.sequence)
        } else {
            None
        };
        Ok(ProgressSequencePage { items, next_cursor })
    }

    /// Backwards-compatible default: work status is always the outer sort key,
    /// then highest priority, newest creation time, and stable UUID tie breaker.
    pub fn list_tasks(&self, limit: u32, cursor: Option<&str>) -> Result<TaskPage, TaskError> {
        self.list_tasks_sorted(limit, cursor, SortMode::Priority)
    }

    /// Keyset pages retain the fixed work-status grouping under either secondary
    /// sort. Cursors are tied to their sort mode and validated before querying.
    pub fn list_tasks_sorted(
        &self,
        limit: u32,
        cursor: Option<&str>,
        sort: SortMode,
    ) -> Result<TaskPage, TaskError> {
        self.list_tasks_in_view(limit, cursor, sort, TaskView::All)
    }

    /// Pagination filters each Inbox/List before taking a bounded page.
    pub fn list_tasks_in_view(
        &self,
        limit: u32,
        cursor: Option<&str>,
        sort: SortMode,
        view: TaskView,
    ) -> Result<TaskPage, TaskError> {
        self.query_tasks(
            &TaskQuery {
                view,
                sort,
                ..TaskQuery::default()
            },
            limit,
            cursor,
        )
    }
}

#[cfg(test)]
mod upgrade_lock_tests {
    use super::*;

    #[test]
    fn a_stopped_holder_makes_an_open_say_so_instead_of_hanging() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("tasknotes.db");
        let held = lock_upgrades(&database, Duration::ZERO).unwrap();

        let error = lock_upgrades(&database, Duration::from_millis(100)).unwrap_err();
        assert!(error.to_string().contains("upgrading"), "{error}");
        assert_eq!(error.code(), "storage_unavailable");

        drop(held);
        assert!(lock_upgrades(&database, Duration::ZERO).is_ok());
    }
}

#[cfg(test)]
mod column_tests {
    use super::{COLUMN_COUNT, COLUMNS, DIFFICULTY_COLUMN, WONT_DO_COLUMN, WONT_DO_FROM_COLUMN};

    /// `read_task` reads by position: the constants must follow `COLUMNS`.
    #[test]
    fn column_constants_follow_the_column_list() {
        let names: Vec<&str> = COLUMNS.split(',').map(str::trim).collect();
        assert_eq!(names.len(), COLUMN_COUNT);
        assert_eq!(names[DIFFICULTY_COLUMN], "difficulty");
        assert_eq!(names[WONT_DO_COLUMN], "wont_do");
        assert_eq!(names[WONT_DO_FROM_COLUMN], "wont_do_from");
        for (index, name) in [
            (0, "id"),
            (1, "title"),
            (2, "description"),
            (3, "status"),
            (4, "priority"),
            (5, "progress"),
            (6, "revision"),
            (7, "created_at"),
            (8, "updated_at"),
            (9, "next_step"),
            (10, "list_id"),
            (11, "due_date"),
            (12, "removed_at"),
        ] {
            assert_eq!(names[index], name, "read_task reads {name} at {index}");
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod migrate_to_tests {
    use super::*;

    /// An older Snapshot is brought forward by building its own schema
    /// first (Ticket 08), so every migration must stop at the target it is
    /// given: one that forgot `&& N <= target` would build a newer schema
    /// than the Snapshot's rows.
    #[test]
    fn every_migration_stops_at_the_schema_it_is_asked_for() {
        for target in 2..=SCHEMA_VERSION {
            let mut connection = Connection::open_in_memory().unwrap();
            migrate_to(&mut connection, target).unwrap();
            assert_eq!(database_version(&connection).unwrap(), target);
        }
    }
}
