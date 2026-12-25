//! Export of Tasks and Notes to JSON or Markdown (Ticket 13).
//!
//! Everything is read inside one read transaction, so an export is a
//! consistent picture even while other processes write. Removed items are
//! exported and labeled (they stay recoverable in Tasknotes; an export
//! deletes nothing). Note Folders keep their tree: JSON records each
//! folder's `parent_id`, Markdown nests directories.
//!
//! Exclude from AI (ADR-0004): an AI-facing interface exports exactly what
//! it may read, never an excluded Note or a link to one, and cannot ask for
//! more (`PrivateExportDesktopOnly`). The desktop is the person themself:
//! private Notes are left out unless they choose to include them.
//!
//! An export never overwrites: it is written beside the destination under a
//! hidden partial name, every file created fresh (0600, directories 0700,
//! like backups) and synced, then moved into place without replacing
//! anything (`publish`).

// Exports are written to files on native targets only.
#![cfg_attr(target_arch = "wasm32", allow(unused_imports, dead_code))]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::db::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::calendar::TimeZone;
use crate::style::Style;
use crate::tasks::{Difficulty, Priority, Task, TaskError, TaskStore, WorkStatus, current_millis};

/// The version of the export document's shape, sent as `format_version`.
pub const EXPORT_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    /// One JSON file with every record and its ids.
    Json,
    /// A directory: `Tasks/<List>.md` and `Notes/<folder>/<Note>.md`.
    Markdown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub format: ExportFormat,
    /// A file (JSON) or directory (Markdown) that must not exist yet.
    pub destination: PathBuf,
    /// Include Notes marked Exclude from AI. Only the desktop may ask.
    pub include_private_notes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSummary {
    pub destination: PathBuf,
    pub format: ExportFormat,
    pub lists: usize,
    pub tasks: usize,
    pub note_folders: usize,
    pub notes: usize,
    pub note_links: usize,
    /// How many of the exported Notes are marked Exclude from AI.
    pub private_notes: usize,
}

#[derive(Serialize, Deserialize)]
struct Document {
    format: String,
    format_version: u32,
    schema_version: i64,
    exported_at: i64,
    includes_private_notes: bool,
    lists: Vec<ListRecord>,
    tasks: Vec<TaskRecord>,
    note_folders: Vec<FolderRecord>,
    notes: Vec<NoteRecord>,
    note_links: Vec<LinkRecord>,
    /// Images in Tasks' notes, each with its bytes in Base64; a Task's notes
    /// refer to one as `tasknotes-image:<id>`.
    task_images: Vec<ImageRecord>,
}

#[derive(Serialize, Deserialize)]
struct ImageRecord {
    id: String,
    task_id: String,
    media_type: String,
    created_at: i64,
    data_base64: String,
    #[serde(skip, default)]
    bytes: Vec<u8>,
}

fn summary_of(document: &Document, format: ExportFormat, destination: &Path) -> ExportSummary {
    ExportSummary {
        destination: destination.to_path_buf(),
        format,
        lists: document.lists.len(),
        tasks: document.tasks.len(),
        note_folders: document.note_folders.len(),
        notes: document.notes.len(),
        note_links: document.note_links.len(),
        private_notes: document.notes.iter().filter(|n| n.exclude_from_ai).count(),
    }
}

/// Writes `document` to a new file or directory at `destination`, through a
/// hidden partial copy published in one rename.
#[cfg(not(target_arch = "wasm32"))]
fn write_document(
    document: &Document,
    format: ExportFormat,
    destination: &Path,
) -> Result<ExportSummary, TaskError> {
    let name = destination
        .file_name()
        .ok_or(TaskError::InvalidExportDestination)?
        .to_string_lossy()
        .into_owned();
    if destination.symlink_metadata().is_ok() {
        return Err(TaskError::ExportDestinationExists);
    }
    let summary = summary_of(document, format, destination);
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let partial = parent.join(format!(".{name}.partial-{}", Uuid::new_v4().simple()));
    let written = match format {
        ExportFormat::Json => serde_json::to_vec_pretty(document)
            .map_err(std::io::Error::other)
            .and_then(|bytes| write_private(&partial, &bytes)),
        ExportFormat::Markdown => write_markdown(document, &partial, &mut OnDisk),
    };
    let finished = written
        .and_then(|()| publish(&partial, destination, format))
        .and_then(|()| crate::backup::sync_dir(parent));
    if let Err(error) = finished {
        let _ = fs::remove_dir_all(&partial).or_else(|_| fs::remove_file(&partial));
        return Err(if error.kind() == std::io::ErrorKind::AlreadyExists {
            TaskError::ExportDestinationExists
        } else {
            error.into()
        });
    }
    Ok(summary)
}

/// Standard Base64 with padding back to bytes; `None` for anything else.
#[cfg(not(target_arch = "wasm32"))]
fn from_base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - pad] {
            n = (n << 6) | value(c)?;
        }
        n <<= 6 * pad as u32;
        let decoded = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&decoded[..3 - pad]);
    }
    Some(out)
}

/// Writes an export document received from an Account (the CLI with an
/// Agent Key: its JSON export, which never holds a Note excluded from AI)
/// to a new file or directory here, as `export_data` writes its own.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_received_export(
    json: &[u8],
    format: ExportFormat,
    destination: &Path,
) -> Result<ExportSummary, TaskError> {
    let mut document: Document =
        serde_json::from_slice(json).map_err(|e| TaskError::InvalidCommand(e.to_string()))?;
    if document.includes_private_notes {
        return Err(TaskError::PrivateExportDesktopOnly);
    }
    for image in &mut document.task_images {
        image.bytes = from_base64(&image.data_base64).ok_or_else(|| {
            TaskError::InvalidCommand("An exported image is not Base64".to_owned())
        })?;
    }
    write_document(&document, format, destination)
}

#[cfg(test)]
mod base64_tests {
    #[test]
    fn base64_goes_there_and_back() {
        for bytes in [
            &b""[..],
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            &[0, 255, 7],
        ] {
            assert_eq!(
                super::from_base64(&super::base64(bytes)).as_deref(),
                Some(bytes)
            );
        }
        for bad in ["Zg", "Zg=a", "Z===", "Zm9v!A==", "Zg==Zg=="] {
            assert_eq!(super::from_base64(bad), None, "{bad}");
        }
    }
}

/// Standard Base64 with padding (RFC 4648), for images in a JSON export.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> shift) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[derive(Serialize, Deserialize)]
struct ListRecord {
    id: String,
    /// The List it sits inside, or `null` at the top level (ADR 0009).
    parent_id: Option<String>,
    name: String,
    revision: i64,
    created_at: i64,
    updated_at: i64,
    removed: bool,
    position: i64,
    /// `icon` and `color`, each `null` for the default look.
    #[serde(flatten)]
    style: Style,
}

#[derive(Serialize, Deserialize)]
struct TaskRecord {
    id: String,
    title: String,
    description: String,
    status: WorkStatus,
    priority: Priority,
    /// `null` for No Difficulty.
    difficulty: Option<Difficulty>,
    progress: i64,
    /// A Completed Task set aside rather than finished (ADR 0008).
    wont_do: bool,
    next_step: String,
    list_id: Option<String>,
    /// Its place in its List's Custom Order (ADR 0010): lower comes first
    /// within a work-status group.
    position: i64,
    deadline: Option<String>,
    tags: Vec<String>,
    revision: i64,
    created_at: i64,
    updated_at: i64,
    removed: bool,
    /// The Lists it is also shown in besides `list_id` (batch 4).
    also_in: Vec<String>,
    progress_entries: Vec<ProgressRecord>,
    /// The checklist in its order, Removed items too (marked `removed`).
    subtasks: Vec<SubtaskRecord>,
}

#[derive(Serialize, Deserialize)]
struct SubtaskRecord {
    id: String,
    text: String,
    done: bool,
    removed: bool,
    created_at: i64,
    updated_at: i64,
}

#[derive(Serialize, Deserialize)]
struct ProgressRecord {
    created_at: i64,
    previous_status: String,
    status: String,
    previous_progress: i64,
    progress: i64,
    previous_wont_do: bool,
    wont_do: bool,
    note: String,
    next_step: String,
}

#[derive(Serialize, Deserialize)]
struct FolderRecord {
    id: String,
    parent_id: Option<String>,
    name: String,
    revision: i64,
    created_at: i64,
    updated_at: i64,
    removed: bool,
    position: i64,
    /// `icon` and `color`, each `null` for the default look.
    #[serde(flatten)]
    style: Style,
}

#[derive(Serialize, Deserialize)]
struct NoteRecord {
    id: String,
    folder_id: Option<String>,
    title: String,
    markdown: String,
    pinned: bool,
    exclude_from_ai: bool,
    revision: i64,
    created_at: i64,
    updated_at: i64,
    removed: bool,
}

#[derive(Serialize, Deserialize)]
struct LinkRecord {
    id: String,
    task_id: String,
    note_id: String,
    linked_at: i64,
    unlinked_at: Option<i64>,
}

impl TaskStore {
    #[cfg(not(target_arch = "wasm32"))]
    /// Write every Task, List, Note Folder, Note and Note Link this
    /// interface may read to a new file or directory.
    pub fn export_data(&self, request: ExportRequest) -> Result<ExportSummary, TaskError> {
        if request.include_private_notes && self.hides_private() {
            return Err(TaskError::PrivateExportDesktopOnly);
        }
        if request.destination.file_name().is_none() {
            return Err(TaskError::InvalidExportDestination);
        }
        if request.destination.symlink_metadata().is_ok() {
            return Err(TaskError::ExportDestinationExists);
        }
        let conn = self.connect()?;
        let document = {
            // One read transaction: the whole export is one consistent state.
            let tx = conn.transaction()?;
            let document =
                self.read_document(&tx, request.include_private_notes, &|_: &str| None)?;
            tx.commit()?;
            document
        };
        write_document(&document, request.format, &request.destination)
    }

    /// The JSON export as bytes, for a host that has no files: the Worker,
    /// which reads each image the database does not hold from R2 and gives
    /// it through `images` (ADR 0020). Every image is embedded; one whose
    /// bytes neither holds is `TaskImageElsewhere`, and nothing is exported.
    pub fn export_json(
        &self,
        include_private_notes: bool,
        images: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<Vec<u8>, TaskError> {
        if include_private_notes && self.hides_private() {
            return Err(TaskError::PrivateExportDesktopOnly);
        }
        let conn = self.connect()?;
        let tx = conn.transaction()?;
        let document = self.read_document(&tx, include_private_notes, images)?;
        tx.commit()?;
        serde_json::to_vec_pretty(&document).map_err(|e| TaskError::InvalidCommand(e.to_string()))
    }

    /// The Markdown export as files in memory, for a browser, and its
    /// summary with `name` as where it goes. An image whose bytes are only
    /// online is `TaskImageElsewhere` (`images_elsewhere` names them).
    #[cfg(not(durable_object))]
    pub fn export_markdown_files(
        &self,
        include_private_notes: bool,
        name: &str,
    ) -> Result<(ExportSummary, Vec<ExportedFile>), TaskError> {
        if include_private_notes && self.hides_private() {
            return Err(TaskError::PrivateExportDesktopOnly);
        }
        let conn = self.connect()?;
        let tx = conn.transaction()?;
        let document = self.read_document(&tx, include_private_notes, &|_: &str| None)?;
        tx.commit()?;
        let mut files = InMemory::default();
        write_markdown(&document, Path::new(""), &mut files)?;
        Ok((
            summary_of(&document, ExportFormat::Markdown, Path::new(name)),
            files.0,
        ))
    }

    /// The images this database only describes, their bytes kept elsewhere.
    pub fn images_elsewhere(&self) -> Result<Vec<String>, TaskError> {
        collect(
            &*self.connect()?,
            "SELECT id FROM task_images WHERE bytes IS NULL ORDER BY id",
            |row| row.get(0),
        )
    }

    fn read_document(
        &self,
        conn: &Connection,
        include_private: bool,
        images: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<Document, TaskError> {
        // An AI interface never gets here with `include_private` (refused
        // above), so it always reads only what is shared with AI.
        let note_shown = if include_private {
            self.note_shown_sql("notes")
        } else {
            crate::privacy::shared_with_ai_sql("notes")
        };
        let lists = collect(
            conn,
            "SELECT id, name, revision, created_at, updated_at, removed_at, position, icon, color,
                    parent_id FROM lists
             ORDER BY coalesce(parent_id, ''), position, id",
            |row| {
                Ok(ListRecord {
                    id: row.get(0)?,
                    parent_id: row.get(9)?,
                    name: row.get(1)?,
                    revision: row.get(2)?,
                    created_at: row.get(3)?,
                    updated_at: row.get(4)?,
                    removed: row.get::<_, Option<i64>>(5)?.is_some(),
                    position: row.get(6)?,
                    style: Style::read(row, 7)?,
                })
            },
        )?;
        let (mut tasks, positions): (Vec<Task>, Vec<i64>) = collect(
            conn,
            &format!(
                "SELECT {}, position FROM tasks ORDER BY created_at, id",
                crate::tasks::COLUMNS
            ),
            |row| {
                Ok((
                    crate::tasks::read_task(row)?,
                    row.get::<_, i64>(crate::tasks::COLUMN_COUNT)?,
                ))
            },
        )?
        .into_iter()
        .unzip();
        // Bounded statements, well below SQLite's variable limit.
        for chunk in tasks.chunks_mut(crate::db::MAX_PARAMETERS) {
            crate::organization::hydrate_tags(conn, chunk)?;
            crate::also_in::hydrate_also_in(conn, chunk)?;
        }
        let mut history: HashMap<String, Vec<ProgressRecord>> = HashMap::new();
        for (task_id, entry) in collect(
            conn,
            "SELECT task_id, created_at, previous_status, status, previous_progress, progress,
                    note, next_step, previous_wont_do, wont_do
             FROM progress_entries ORDER BY sequence",
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    ProgressRecord {
                        created_at: row.get(1)?,
                        previous_status: row.get(2)?,
                        status: row.get(3)?,
                        previous_progress: row.get(4)?,
                        progress: row.get(5)?,
                        note: row.get(6)?,
                        next_step: row.get(7)?,
                        previous_wont_do: row.get(8)?,
                        wont_do: row.get(9)?,
                    },
                ))
            },
        )? {
            history.entry(task_id).or_default().push(entry);
        }
        let mut checklists: HashMap<String, Vec<SubtaskRecord>> = HashMap::new();
        for (task_id, item) in collect(
            conn,
            "SELECT task_id, id, text, done, removed_at IS NOT NULL, created_at, updated_at
             FROM task_subtasks ORDER BY task_id, position, id",
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    SubtaskRecord {
                        id: row.get(1)?,
                        text: row.get(2)?,
                        done: row.get(3)?,
                        removed: row.get(4)?,
                        created_at: row.get(5)?,
                        updated_at: row.get(6)?,
                    },
                ))
            },
        )? {
            checklists.entry(task_id).or_default().push(item);
        }
        let tasks = tasks
            .into_iter()
            .zip(positions)
            .map(|(task, position)| TaskRecord {
                progress_entries: history.remove(&task.id).unwrap_or_default(),
                subtasks: checklists.remove(&task.id).unwrap_or_default(),
                also_in: task.also_in.clone(),
                id: task.id,
                title: task.title,
                description: task.description,
                status: task.status,
                priority: task.priority,
                difficulty: task.difficulty,
                progress: i64::from(task.progress),
                wont_do: task.wont_do,
                next_step: task.next_step,
                list_id: task.list_id,
                position,
                deadline: task.due_date,
                tags: task.tags,
                revision: task.revision,
                created_at: task.created_at,
                updated_at: task.updated_at,
                removed: task.removed,
            })
            .collect();
        let note_folders = collect(
            conn,
            "SELECT id, parent_id, name, revision, created_at, updated_at, removed_at, position,
               icon, color
             FROM note_folders ORDER BY coalesce(parent_id, ''), position, id",
            |row| {
                Ok(FolderRecord {
                    id: row.get(0)?,
                    parent_id: row.get(1)?,
                    name: row.get(2)?,
                    revision: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                    removed: row.get::<_, Option<i64>>(6)?.is_some(),
                    position: row.get(7)?,
                    style: Style::read(row, 8)?,
                })
            },
        )?;
        let notes = collect(
            conn,
            &format!(
                "SELECT {} FROM notes WHERE {note_shown} ORDER BY created_at, id",
                crate::notes::COLUMNS
            ),
            crate::notes::read_note,
        )?
        .into_iter()
        .map(|note| NoteRecord {
            id: note.id,
            folder_id: note.folder_id,
            title: note.title,
            markdown: note.markdown,
            pinned: note.pinned,
            exclude_from_ai: note.exclude_from_ai,
            revision: note.revision,
            created_at: note.created_at,
            updated_at: note.updated_at,
            removed: note.removed,
        })
        .collect();
        let note_links = collect(
            conn,
            &format!(
                "SELECT l.id, l.task_id, l.note_id, l.linked_at, l.unlinked_at
                 FROM task_note_links l
                 WHERE EXISTS (SELECT 1 FROM notes WHERE notes.id = l.note_id AND {note_shown})
                 ORDER BY l.linked_at, l.id"
            ),
            |row| {
                Ok(LinkRecord {
                    id: row.get(0)?,
                    task_id: row.get(1)?,
                    note_id: row.get(2)?,
                    linked_at: row.get(3)?,
                    unlinked_at: row.get(4)?,
                })
            },
        )?;
        let task_images = collect(
            conn,
            "SELECT id, task_id, media_type, created_at, bytes FROM task_images
             ORDER BY created_at, id",
            |row| {
                let id: String = row.get(0)?;
                let bytes: Option<Vec<u8>> = row.get(4)?;
                Ok((id, bytes, row.get(1)?, row.get(2)?, row.get(3)?))
            },
        )?
        .into_iter()
        .map(|(id, bytes, task_id, media_type, created_at)| {
            let bytes = bytes
                .or_else(|| images(&id))
                .ok_or(TaskError::TaskImageElsewhere)?;
            Ok(ImageRecord {
                id,
                task_id,
                media_type,
                created_at,
                data_base64: base64(&bytes),
                bytes,
            })
        })
        .collect::<Result<Vec<_>, TaskError>>()?;
        Ok(Document {
            format: "tasknotes-export".to_owned(),
            format_version: EXPORT_FORMAT_VERSION,
            schema_version: crate::db::schema_version(conn)?,
            exported_at: current_millis()?,
            includes_private_notes: include_private,
            lists,
            tasks,
            note_folders,
            notes,
            note_links,
            task_images,
        })
    }
}

fn collect<T>(
    conn: &Connection,
    sql: &str,
    read: impl FnMut(&crate::db::Row<'_>) -> crate::db::Result<T>,
) -> Result<Vec<T>, TaskError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params_from_iter(std::iter::empty::<i64>()), read)?;
    Ok(rows.collect::<crate::db::Result<_>>()?)
}

/// Where a Markdown export goes: a directory on disk, or files held in
/// memory for a browser to hand over as one archive.
#[cfg(not(durable_object))]
trait Shelf {
    /// A new directory; its parent is there already.
    fn dir(&mut self, path: &Path) -> std::io::Result<()>;
    /// A directory and any parent it lacks.
    fn dirs(&mut self, path: &Path) -> std::io::Result<()>;
    /// A new file.
    fn file(&mut self, path: &Path, bytes: &[u8]) -> std::io::Result<()>;
}

#[cfg(not(target_arch = "wasm32"))]
struct OnDisk;

#[cfg(not(target_arch = "wasm32"))]
impl Shelf for OnDisk {
    fn dir(&mut self, path: &Path) -> std::io::Result<()> {
        private_dir(path)
    }
    fn dirs(&mut self, path: &Path) -> std::io::Result<()> {
        fs::create_dir_all(path)
    }
    fn file(&mut self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        write_private(path, bytes)
    }
}

/// A file of an export: its path with `/` between names, and its bytes.
pub type ExportedFile = (String, Vec<u8>);

/// Files only; an empty Note Folder leaves nothing, as in any archive.
#[cfg(not(durable_object))]
#[derive(Default)]
struct InMemory(Vec<ExportedFile>);

#[cfg(not(durable_object))]
impl Shelf for InMemory {
    fn dir(&mut self, _: &Path) -> std::io::Result<()> {
        Ok(())
    }
    fn dirs(&mut self, _: &Path) -> std::io::Result<()> {
        Ok(())
    }
    fn file(&mut self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let names: Vec<_> = path.iter().map(|name| name.to_string_lossy()).collect();
        self.0.push((names.join("/"), bytes.to_vec()));
        Ok(())
    }
}

#[cfg(not(durable_object))]
/// `Tasks/<List>.md` (Inbox for Tasks in no List), `Notes/<folder tree>/
/// <Note title>.md` with a front-matter header, and a README.
fn write_markdown(doc: &Document, root: &Path, shelf: &mut dyn Shelf) -> std::io::Result<()> {
    shelf.dir(root)?;
    shelf.file(&root.join("README.md"), readme(doc).as_bytes())?;

    let tasks_dir = root.join("Tasks");
    shelf.dir(&tasks_dir)?;
    let mut names = Names::default();
    let mut groups: Vec<(Option<&str>, String, PathBuf)> =
        vec![(None, "Inbox".to_owned(), names.file(&tasks_dir, "Inbox"))];
    // A List inside another is written as `<parent>/<List>.md`, next to
    // `<parent>.md`, so the folders on disk keep the nesting (ADR 0009).
    let tree: Vec<Placed> = doc
        .lists
        .iter()
        .map(|l| Placed {
            id: &l.id,
            parent_id: l.parent_id.as_deref(),
            label: labeled(&l.name, l.removed),
        })
        .collect();
    for (id, file) in place_tree(&tree, &tasks_dir, &mut names) {
        let heading = tree
            .iter()
            .find(|l| l.id == id)
            .map(|l| l.label.clone())
            .unwrap_or_default();
        groups.push((Some(id), heading, file));
    }
    for (list_id, heading, file) in groups {
        let tasks: Vec<&TaskRecord> = doc
            .tasks
            .iter()
            .filter(|t| t.list_id.as_deref() == list_id)
            .collect();
        let mut text = format!("# {heading}\n");
        // Images sit in `Tasks/images/`; a nested List's file climbs to it.
        let depth = file
            .parent()
            .and_then(|dir| dir.strip_prefix(&tasks_dir).ok())
            .map_or(0, |inside| inside.components().count());
        let images_dir = format!("{}images/", "../".repeat(depth));
        for task in tasks {
            let mut markdown = task_markdown(task);
            // Every image the notes name, also one copied from another Task's notes.
            for image in &doc.task_images {
                markdown = markdown.replace(
                    &format!("({}{})", crate::task_images::IMAGE_SCHEME, image.id),
                    &format!(
                        "({images_dir}{}.{})",
                        image.id,
                        crate::task_images::extension_of(&image.media_type)
                    ),
                );
            }
            text.push_str(&markdown);
        }
        if let Some(dir) = file.parent() {
            shelf.dirs(dir)?;
        }
        shelf.file(&file, text.as_bytes())?;
    }

    if !doc.task_images.is_empty() {
        let images = tasks_dir.join("images");
        shelf.dir(&images)?;
        for image in &doc.task_images {
            let name = format!(
                "{}.{}",
                image.id,
                crate::task_images::extension_of(&image.media_type)
            );
            shelf.file(&images.join(name), &image.bytes)?;
        }
    }

    let notes_dir = root.join("Notes");
    shelf.dir(&notes_dir)?;
    let folders: Vec<Placed> = doc
        .note_folders
        .iter()
        .map(|f| Placed {
            id: &f.id,
            parent_id: f.parent_id.as_deref(),
            label: labeled(&f.name, f.removed),
        })
        .collect();
    let folder_dirs: HashMap<&str, PathBuf> = place_tree(&folders, &notes_dir, &mut names)
        .into_iter()
        .map(|(id, file)| (id, file.with_extension("")))
        .collect();
    // Parents sort before their children.
    let mut dirs: Vec<&PathBuf> = folder_dirs.values().collect();
    dirs.sort();
    for dir in dirs {
        shelf.dir(dir)?;
    }
    let mut linked: HashMap<&str, Vec<&str>> = HashMap::new();
    for link in doc.note_links.iter().filter(|l| l.unlinked_at.is_none()) {
        linked.entry(&link.note_id).or_default().push(&link.task_id);
    }
    for note in &doc.notes {
        let dir = note
            .folder_id
            .as_deref()
            .and_then(|id| folder_dirs.get(id))
            .unwrap_or(&notes_dir);
        let tasks = linked.get(note.id.as_str()).cloned().unwrap_or_default();
        shelf.file(
            &names.file(dir, &note.title),
            note_markdown(note, &tasks).as_bytes(),
        )?;
    }
    Ok(())
}

fn readme(doc: &Document) -> String {
    format!(
        "# Tasknotes export\n\n\
         Exported {} (UTC), Tasknotes data schema {}.\n\n\
         - `Tasks/`: one file per List; `Inbox.md` holds Tasks in no List.\n\
         - `Notes/`: Notes as Markdown files in their Note Folder tree.\n\
         - Items marked (Removed) are in Removed in Tasknotes and can still be restored there.\n\
         - Notes marked Exclude from AI: {}.\n",
        iso_time(doc.exported_at),
        doc.schema_version,
        if doc.includes_private_notes {
            "included"
        } else {
            "not included"
        },
    )
}

fn task_markdown(task: &TaskRecord) -> String {
    let mut text = format!("\n## {}\n\n", labeled(&task.title, task.removed));
    text.push_str(&format!(
        "- Status: {}{} · Priority: {} · Progress: {}%\n",
        status_label(task.status),
        if task.wont_do { " (Won't Do)" } else { "" },
        priority_label(task.priority),
        task.progress
    ));
    if let Some(difficulty) = task.difficulty {
        text.push_str(&format!("- Difficulty: {}\n", difficulty_label(difficulty)));
    }
    if let Some(deadline) = &task.deadline {
        text.push_str(&format!("- Deadline: {deadline}\n"));
    }
    if !task.tags.is_empty() {
        text.push_str(&format!("- Tags: {}\n", task.tags.join(", ")));
    }
    if !task.next_step.is_empty() {
        text.push_str(&format!("- Next Step: {}\n", task.next_step));
    }
    text.push_str(&format!(
        "- Created: {} · Updated: {}\n- Id: {}\n",
        iso_time(task.created_at),
        iso_time(task.updated_at),
        task.id
    ));
    if !task.description.is_empty() {
        text.push_str(&format!("\n{}\n", task.description.trim_end()));
    }
    let shown: Vec<&SubtaskRecord> = task.subtasks.iter().filter(|item| !item.removed).collect();
    if !shown.is_empty() {
        text.push_str("\n### Subtasks\n\n");
        for item in shown {
            // Later lines of a long item stay inside it.
            let body = item.text.lines().collect::<Vec<_>>().join("\n  ");
            text.push_str(&format!(
                "- [{}] {body}\n",
                if item.done { "x" } else { " " }
            ));
        }
    }
    if !task.progress_entries.is_empty() {
        text.push_str("\n### Progress history\n\n");
        for entry in &task.progress_entries {
            text.push_str(&format!(
                "- {}: {} at {}%",
                iso_time(entry.created_at),
                if entry.wont_do {
                    "won't do".to_owned()
                } else {
                    entry.status.replace('_', " ")
                },
                entry.progress
            ));
            if !entry.note.is_empty() {
                text.push_str(&format!(" — {}", entry.note));
            }
            text.push('\n');
        }
    }
    text
}

fn note_markdown(note: &NoteRecord, linked_tasks: &[&str]) -> String {
    // JSON strings are valid YAML scalars, so the header parses either way.
    let quote = |s: &str| serde_json::Value::from(s).to_string();
    let mut text = String::from("---\n");
    text.push_str(&format!("id: {}\n", quote(&note.id)));
    text.push_str(&format!("created: {}\n", quote(&iso_time(note.created_at))));
    text.push_str(&format!("updated: {}\n", quote(&iso_time(note.updated_at))));
    text.push_str(&format!("pinned: {}\n", note.pinned));
    text.push_str(&format!("removed: {}\n", note.removed));
    text.push_str(&format!("exclude_from_ai: {}\n", note.exclude_from_ai));
    let tasks: Vec<String> = linked_tasks.iter().map(|id| quote(id)).collect();
    text.push_str(&format!("linked_tasks: [{}]\n", tasks.join(", ")));
    text.push_str("---\n\n");
    text.push_str(&note.markdown);
    if !note.markdown.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn labeled(name: &str, removed: bool) -> String {
    if removed {
        format!("{name} (Removed)")
    } else {
        name.to_owned()
    }
}

fn status_label(status: WorkStatus) -> &'static str {
    match status {
        WorkStatus::InProgress => "In Progress",
        WorkStatus::Ready => "Ready",
        WorkStatus::Completed => "Completed",
    }
}

fn difficulty_label(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::VeryEasy => "Very Easy",
        Difficulty::Easy => "Easy",
        Difficulty::Medium => "Medium",
        Difficulty::Hard => "Hard",
        Difficulty::VeryHard => "Very Hard",
    }
}

fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::VeryLow => "Very Low",
        Priority::Low => "Low",
        Priority::Medium => "Medium",
        Priority::High => "High",
        Priority::VeryHigh => "Very High",
    }
}

/// A file or directory name for an export made at `now_ms`, such as
/// `Tasknotes export 2026-10-26 09.15.json` on the clock in `zone`, so the
/// name matches the time the person sees (no `:` for Finder).
pub fn suggested_name(format: ExportFormat, now_ms: i64, zone: TimeZone) -> String {
    let stamp = iso_time(now_ms + zone.offset_ms(now_ms)).replace(':', ".");
    match format {
        ExportFormat::Json => format!("Tasknotes export {stamp}.json"),
        ExportFormat::Markdown => format!("Tasknotes export {stamp}"),
    }
}

/// `2026-10-26 09:15` for Unix milliseconds, UTC.
fn iso_time(ms: i64) -> String {
    let (year, month, day) =
        crate::calendar::civil_from_days(ms.div_euclid(crate::calendar::DAY_MS));
    let minutes = ms.rem_euclid(86_400_000) / 60_000;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        minutes / 60,
        minutes % 60
    )
}

/// A List or Note Folder as a Markdown export lays out its tree: its id, the
/// id of the one it sits in (None at the top), and the name its file gets.
struct Placed<'a> {
    id: &'a str,
    parent_id: Option<&'a str>,
    label: String,
}

#[cfg(not(durable_object))]
/// A unique `<dir>/<label>.md` for each item, its children under
/// `<dir>/<label>/`, in the order given. Parents come before children; a
/// damaged (cyclic) tree is cut at `root`.
fn place_tree<'a>(items: &[Placed<'a>], root: &Path, names: &mut Names) -> Vec<(&'a str, PathBuf)> {
    let mut files: HashMap<&str, PathBuf> = HashMap::new();
    let mut placed = Vec::with_capacity(items.len());
    let mut pending: Vec<&Placed<'a>> = items.iter().collect();
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|item| {
            let dir = match item.parent_id {
                None => root.to_path_buf(),
                Some(id) => match files.get(id) {
                    Some(file) => file.with_extension(""),
                    None => return true,
                },
            };
            let file = names.file(&dir, &item.label);
            files.insert(item.id, file.clone());
            placed.push((item.id, file));
            false
        });
        if pending.len() == before {
            for item in pending.drain(..) {
                let file = names.file(root, &item.label);
                files.insert(item.id, file.clone());
                placed.push((item.id, file));
            }
        }
    }
    placed
}

#[cfg(not(durable_object))]
/// File names unique per directory as macOS file systems compare them:
/// ignoring case and Unicode form, so a precomposed "Café" and one with a
/// combining accent are one name.
#[derive(Default)]
struct Names {
    taken: HashMap<PathBuf, std::collections::HashSet<String>>,
}

#[cfg(not(durable_object))]
impl Names {
    /// A safe, unused `<dir>/<name>.md` for a title.
    fn file(&mut self, dir: &Path, title: &str) -> PathBuf {
        let base = safe_name(title);
        let taken = self.taken.entry(dir.to_path_buf()).or_default();
        let mut candidate = base.clone();
        let mut n = 2;
        while !taken.insert(crate::text_fold::fold(&candidate)) {
            candidate = format!("{base} ({n})");
            n += 1;
        }
        dir.join(format!("{candidate}.md"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// A new file only the person's account can read, written and synced.
/// `create_new`: an existing file is an error, never overwritten.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = crate::backup::private_file(path, true)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(target_arch = "wasm32"))]
/// A new directory only the person's account can open.
fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

#[cfg(not(target_arch = "wasm32"))]
/// Move a finished export into place without replacing anything. A file
/// is hard-linked to its name, which fails if the name is taken, then the
/// partial name is removed; a file system without hard links falls back
/// to a checked rename. A directory is renamed: `rename` refuses a
/// non-empty directory or a file at the destination (an empty directory
/// created there in the meantime is replaced, which loses nothing).
fn publish(partial: &Path, destination: &Path, format: ExportFormat) -> std::io::Result<()> {
    if format == ExportFormat::Json {
        match fs::hard_link(partial, destination) {
            Ok(()) => return fs::remove_file(partial),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Err(error),
            Err(_) => {}
        }
    }
    if destination.symlink_metadata().is_ok() {
        return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
    }
    fs::rename(partial, destination)
}

/// A title as a file name: no path separators, reserved or control
/// characters, no leading dot, at most 80 characters.
fn safe_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '-'
            } else {
                c
            }
        })
        .take(80)
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    if trimmed.is_empty() {
        "Untitled".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_safe_unique_file_names() {
        assert_eq!(safe_name("a/b: c?"), "a-b- c-");
        assert_eq!(safe_name("../secret"), "-secret");
        assert_eq!(safe_name("   "), "Untitled");
        assert_eq!(safe_name(".hidden"), "hidden");
        let mut names = Names::default();
        let dir = Path::new("/x");
        assert_eq!(names.file(dir, "Plan"), dir.join("Plan.md"));
        assert_eq!(names.file(dir, "plan"), dir.join("plan (2).md"));
        assert_eq!(names.file(dir, "Plan"), dir.join("Plan (3).md"));
    }

    #[test]
    fn exports_get_a_dated_name() {
        let now = 1_793_006_795_568;
        assert_eq!(
            suggested_name(ExportFormat::Json, now, TimeZone::UTC),
            "Tasknotes export 2026-10-26 09.26.json"
        );
        assert_eq!(
            suggested_name(ExportFormat::Markdown, now, TimeZone::UTC),
            "Tasknotes export 2026-10-26 09.26"
        );
    }

    #[test]
    fn an_export_name_shows_the_time_on_the_persons_clock() {
        let late_evening = 1_793_006_795_568 + 10 * 3_600_000;
        assert_eq!(
            suggested_name(
                ExportFormat::Json,
                late_evening,
                TimeZone::Fixed { minutes: 7 * 60 }
            ),
            "Tasknotes export 2026-10-27 02.26.json"
        );
    }

    #[test]
    fn times_are_written_in_utc() {
        assert_eq!(iso_time(0), "1970-01-01 00:00");
        assert_eq!(iso_time(1_793_006_795_568), "2026-10-26 09:26");
    }
}
