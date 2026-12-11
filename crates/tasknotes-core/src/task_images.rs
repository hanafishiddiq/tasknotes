//! Images in a Task's notes (owner, batch 4, 2026-11-18). An image is kept
//! in the database, so every backup and restore carries it, and the Task's
//! notes hold a short reference, `![image](tasknotes-image:ID)`, that the
//! window draws as the image. Only PNG, JPEG, GIF and WebP, checked by their
//! own first bytes (never SVG, which can carry scripts), at most 10 MB each.
//! An image is never deleted: removing its reference from the notes leaves
//! it in the file, as Removed leaves everything (ADR 0002).
//!
//! Online (ADR 0020, schema v32) the bytes live in R2 and the row keeps
//! only the image's description: id, type, size, SHA-256 and when it was
//! added. The Worker stores the bytes and records the row with
//! [`TaskStore::run_stored_image`]. A file keeps the bytes in the row, with
//! the same description beside them.

use crate::db::{OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::audit::AuditAction;
use crate::tasks::{CreateTask, Task, TaskError, TaskStore, current_millis, validated_text};

/// The largest image kept: a screenshot or a phone photo fits.
pub const TASK_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// How a reference to an image is written in a Task's notes.
pub const IMAGE_SCHEME: &str = "tasknotes-image:";

/// An image's description, without its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskImage {
    pub id: String,
    pub task_id: String,
    pub media_type: String,
    /// Bytes.
    pub size: i64,
    pub created_at: i64,
    /// SHA-256 of the bytes, lowercase hex.
    pub sha256: String,
}

/// An image whose bytes the Worker has already stored in R2, under the
/// Account and `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredImage {
    /// A UUID: also its name in R2.
    pub id: String,
    pub task_id: String,
    pub media_type: String,
    pub size: i64,
    pub sha256: String,
}

impl StoredImage {
    /// The description of `bytes` the Worker received for Task `task_id`,
    /// once they pass the ADR 0012 checks (`check_image`).
    pub fn of(id: &str, task_id: &str, media_type: &str, bytes: &[u8]) -> Result<Self, TaskError> {
        check_image(media_type, bytes)?;
        Ok(Self {
            id: id.to_owned(),
            task_id: task_id.to_owned(),
            media_type: media_type.to_owned(),
            size: bytes.len() as i64,
            sha256: sha256_hex(bytes),
        })
    }
}

impl TaskImage {
    /// Whether `bytes` are exactly this image's: its kind, size and digest.
    /// The Worker takes the bytes of an image a loaded Snapshot names only
    /// when they are.
    pub fn holds(&self, bytes: &[u8]) -> bool {
        check_image(&self.media_type, bytes).is_ok()
            && bytes.len() as i64 == self.size
            && sha256_hex(bytes) == self.sha256
    }
}

/// SHA-256 of `bytes`, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddTaskImage {
    pub task_id: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// An image pasted into the notes of a Task not yet added (batch 5, Ticket
/// 04). The notes already name it by `key`, a fresh UUID the shell gave it,
/// as `![image](tasknotes-image:KEY)`; it is kept under that id.
#[derive(Debug, Clone)]
pub struct DraftImage {
    pub key: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

impl DraftImage {
    /// The drafts a new Task's notes still show, each checked first: one
    /// refused image refuses them all, so nothing is half added. A draft the
    /// notes no longer name (pasted, then deleted) is left out. The Mac app
    /// in an Account checks with this before it adds the Task.
    pub fn shown_in(
        description: &str,
        images: Vec<DraftImage>,
    ) -> Result<Vec<DraftImage>, TaskError> {
        let mut kept = Vec::new();
        for image in images {
            check_image(&image.media_type, &image.bytes)?;
            if Uuid::parse_str(&image.key).is_err() {
                return Err(TaskError::InvalidTaskImage);
            }
            // The closing parenthesis names this image and no longer id.
            if description.contains(&format!("({IMAGE_SCHEME}{})", image.key)) {
                kept.push(image);
            }
        }
        Ok(kept)
    }
}

/// Whether `bytes` may be kept as an image of `media_type`: one of the four
/// kinds, by its own signature, and at most 10 MB. The window checks a draft
/// image with this as it is pasted, before any Task exists.
pub fn check_image(media_type: &str, bytes: &[u8]) -> Result<(), TaskError> {
    if bytes.is_empty() || bytes.len() > TASK_IMAGE_BYTES || !is_image(media_type, bytes) {
        return Err(TaskError::InvalidTaskImage);
    }
    Ok(())
}

/// Whether `image` may be recorded: one of the four kinds, 1 byte to 10 MB,
/// a SHA-256 in lowercase hex and a UUID id. The Worker has checked the
/// bytes' own first bytes before storing them.
fn check_stored(image: &StoredImage) -> Result<(), TaskError> {
    let kind = matches!(
        image.media_type.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    );
    let size = (1..=TASK_IMAGE_BYTES as i64).contains(&image.size);
    let digest = image.sha256.len() == 64
        && image
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let id = Uuid::parse_str(&image.id).is_ok_and(|id| id.hyphenated().to_string() == image.id);
    if kind && size && digest && id {
        Ok(())
    } else {
        Err(TaskError::InvalidTaskImage)
    }
}

/// The Markdown that shows image `id` in a Task's notes.
pub fn image_reference(id: &str) -> String {
    format!("![image]({IMAGE_SCHEME}{id})")
}

/// The file extension an export gives an image of `media_type`.
pub fn extension_of(media_type: &str) -> &'static str {
    match media_type {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "png",
    }
}

/// Whether `bytes` really are an image of `media_type`, by its signature.
fn is_image(media_type: &str, bytes: &[u8]) -> bool {
    match media_type {
        "image/png" => bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
        "image/jpeg" => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "image/webp" => bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

/// Schema v26: images in Tasks' notes. The CHECKs hold whoever writes the
/// file to the core's kinds and size. `IF NOT EXISTS`: a file set back to an
/// older version keeps its images.
pub(crate) fn migrate_v26(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_images (
            id TEXT PRIMARY KEY NOT NULL,
            task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE RESTRICT,
            media_type TEXT NOT NULL
                CHECK(media_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
            bytes BLOB NOT NULL CHECK(length(bytes) BETWEEN 1 AND 10485760),
            created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS task_images_task ON task_images(task_id, created_at);
         PRAGMA user_version = 26;",
    )?;
    Ok(())
}

/// Schema v32 (ADR 0020): each image also records its size and SHA-256, and
/// its bytes may be elsewhere (R2, online). The table is rebuilt to let
/// `bytes` be empty; a file's images keep their bytes and gain a digest.
pub(crate) fn migrate_v32(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(
        "CREATE TABLE task_images_v32 (
            id TEXT PRIMARY KEY NOT NULL,
            task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE RESTRICT,
            media_type TEXT NOT NULL
                CHECK(media_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
            bytes BLOB CHECK(bytes IS NULL OR length(bytes) = size),
            created_at INTEGER NOT NULL,
            size INTEGER NOT NULL CHECK(size BETWEEN 1 AND 10485760),
            sha256 TEXT NOT NULL
                CHECK(length(sha256) = 64 AND sha256 NOT GLOB '*[^0-9a-f]*')
         )",
    )?;
    let mut ids = Vec::new();
    {
        let mut statement = migration.prepare("SELECT id FROM task_images ORDER BY id")?;
        let rows = statement.query_map(params![], |row| row.get::<_, String>(0))?;
        for id in rows {
            ids.push(id?);
        }
    }
    // One image at a time: each may be 10 MB.
    for id in ids {
        let bytes: Vec<u8> = migration.query_row(
            "SELECT bytes FROM task_images WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        migration.execute(
            "INSERT INTO task_images_v32
               (id, task_id, media_type, bytes, created_at, size, sha256)
             SELECT id, task_id, media_type, bytes, created_at, length(bytes), ?2
             FROM task_images WHERE id = ?1",
            params![id, sha256_hex(&bytes)],
        )?;
    }
    migration.execute_batch(
        "DROP TABLE task_images;
         ALTER TABLE task_images_v32 RENAME TO task_images;
         CREATE INDEX task_images_task ON task_images(task_id, created_at);",
    )?;
    crate::commands::add_capture_triggers(migration, "task_images")?;
    crate::db::set_schema_version(migration, 32)?;
    Ok(())
}

const COLUMNS: &str = "id, task_id, media_type, size, created_at, sha256";

fn read_image(row: &Row<'_>) -> crate::db::Result<TaskImage> {
    Ok(TaskImage {
        id: row.get(0)?,
        task_id: row.get(1)?,
        media_type: row.get(2)?,
        size: row.get(3)?,
        created_at: row.get(4)?,
        sha256: row.get(5)?,
    })
}

/// Every image, oldest first, on a connection the caller holds.
pub(crate) fn list_in(conn: &crate::db::Connection) -> Result<Vec<TaskImage>, TaskError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM task_images ORDER BY created_at, id"
    ))?;
    let images = statement
        .query_map(params![], read_image)?
        .collect::<crate::db::Result<Vec<_>>>()?;
    Ok(images)
}

/// Records an image the Worker stored, as one command's write.
pub(crate) fn record_stored(
    store: &TaskStore,
    tx: &Transaction,
    image: &StoredImage,
    now: i64,
) -> Result<TaskImage, TaskError> {
    check_stored(image)?;
    crate::removed::require_writable_task(tx, &image.task_id)?;
    let kept = tx.query_row(
        &format!(
            "INSERT INTO task_images (id, task_id, media_type, created_at, size, sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING {COLUMNS}"
        ),
        params![
            image.id,
            image.task_id,
            image.media_type,
            now,
            image.size,
            image.sha256
        ],
        read_image,
    )?;
    store.audit_applied(tx, AuditAction::TaskImageAdd, &kept.id, None)?;
    Ok(kept)
}

impl TaskStore {
    /// Keeps an image for a Task's notes; the caller writes its reference
    /// (`image_reference`) into the notes. The Task itself is not written.
    pub fn add_task_image(&self, input: AddTaskImage) -> Result<TaskImage, TaskError> {
        self.add_task_image_as(&crate::ids::new_id(), input)
    }

    /// As `add_task_image`, under the id `id` the device chose: a Device
    /// Copy's Pending Change uploads the bytes under the same id (ADR 0020).
    pub(crate) fn add_task_image_as(
        &self,
        id: &str,
        input: AddTaskImage,
    ) -> Result<TaskImage, TaskError> {
        // ADR 0012: images are the person's; AI only keeps references.
        self.require_persons_own()?;
        check_image(&input.media_type, &input.bytes)?;
        let now = current_millis()?;
        self.write(|tx| {
            crate::removed::require_writable_task(tx, &input.task_id)?;
            let image = tx.query_row(
                &format!(
                    "INSERT INTO task_images
                       (id, task_id, media_type, bytes, created_at, size, sha256)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) RETURNING {COLUMNS}"
                ),
                params![
                    id,
                    input.task_id,
                    input.media_type,
                    input.bytes,
                    now,
                    input.bytes.len() as i64,
                    sha256_hex(&input.bytes)
                ],
                read_image,
            )?;
            self.audit_applied(tx, AuditAction::TaskImageAdd, &image.id, None)?;
            Ok(image)
        })
    }

    /// Adds a Task whose notes show images pasted before it existed, all in
    /// one transaction: a refused image, a refused List or notes too long
    /// leave nothing behind. Each draft is kept under its own key, a fresh
    /// UUID the shell gave it, which the notes already name; so a copy pasted
    /// into another Task's notes before this one was added shows too. A draft
    /// the notes no longer show (pasted, then deleted) is not kept.
    pub fn create_task_with_images(
        &self,
        input: CreateTask,
        list_id: Option<&str>,
        images: Vec<DraftImage>,
    ) -> Result<Task, TaskError> {
        let (title, description) = validated_text(&input.title, &input.description)?;
        let kept = DraftImage::shown_in(&description, images)?;
        let now = current_millis()?;
        self.write(|tx| {
            let task = self.insert_new_task(tx, title, description, list_id, now)?;
            for image in kept {
                tx.execute(
                    "INSERT INTO task_images
                       (id, task_id, media_type, bytes, created_at, size, sha256)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        image.key,
                        task.id,
                        image.media_type,
                        image.bytes,
                        now,
                        image.bytes.len() as i64,
                        sha256_hex(&image.bytes)
                    ],
                )?;
                self.audit_applied(tx, AuditAction::TaskImageAdd, &image.key, None)?;
            }
            Ok(task)
        })
    }

    /// An image and its bytes, whatever its Task's disposition: a Removed
    /// Task still shows its notes in Removed.
    /// Online its bytes are in R2: `TaskImageElsewhere`.
    pub fn read_task_image(&self, id: &str) -> Result<(TaskImage, Vec<u8>), TaskError> {
        let conn = self.connect()?;
        let (image, bytes) = conn
            .query_row(
                &format!("SELECT {COLUMNS}, bytes FROM task_images WHERE id = ?1"),
                params![id],
                |row| Ok((read_image(row)?, row.get::<_, Option<Vec<u8>>>(6)?)),
            )
            .optional()?
            .ok_or(TaskError::TaskImageNotFound)?;
        Ok((image, bytes.ok_or(TaskError::TaskImageElsewhere)?))
    }

    /// An image's description, wherever its bytes are.
    pub fn task_image(&self, id: &str) -> Result<TaskImage, TaskError> {
        let conn = self.connect()?;
        conn.query_row(
            &format!("SELECT {COLUMNS} FROM task_images WHERE id = ?1"),
            params![id],
            read_image,
        )
        .optional()?
        .ok_or(TaskError::TaskImageNotFound)
    }

    /// Every image, oldest first: what a Snapshot or an export must carry.
    pub fn list_task_images(&self) -> Result<Vec<TaskImage>, TaskError> {
        list_in(&*self.connect()?)
    }

    /// The bytes every image of the database takes, for the quota (ADR
    /// 0020): Removed Tasks' images too, since nothing is deleted.
    pub fn task_image_bytes(&self) -> Result<i64, TaskError> {
        Ok(self.connect()?.query_row(
            "SELECT coalesce(sum(size), 0) FROM task_images",
            params![],
            |row| row.get(0),
        )?)
    }
}
