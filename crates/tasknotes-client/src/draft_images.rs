//! Images pasted into the notes of a Task not yet added (batch 5, Ticket 04).
//! They wait here, in memory and never on disk, each under a key the notes
//! name it by, until Add task writes the Task and its images in one
//! transaction. Each is checked as it is pasted, so a refusal shows at once.

use std::collections::HashMap;
use std::sync::Mutex;

use tasknotes_core::task_images::{DraftImage, check_image};
use tasknotes_core::tasks::TaskError;
use uuid::Uuid;

/// Enough for a few dozen screenshots; past it, add the Task first.
pub const WAITING_BYTES: usize = 200 * 1024 * 1024;

#[derive(Default)]
pub struct DraftImages(Mutex<HashMap<String, (String, Vec<u8>)>>);

#[derive(Debug)]
pub enum DraftError {
    Refused(TaskError),
    TooMany,
    Gone,
}

impl std::fmt::Display for DraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DraftError::Refused(error) => write!(f, "{error}"),
            DraftError::TooMany => {
                write!(f, "Too many images are waiting; add the Task first")
            }
            DraftError::Gone => write!(f, "An image is no longer available; paste it again"),
        }
    }
}

impl DraftImages {
    /// Keeps a pasted image and answers its key.
    pub fn stage(&self, media_type: String, bytes: Vec<u8>) -> Result<String, DraftError> {
        check_image(&media_type, &bytes).map_err(DraftError::Refused)?;
        let mut waiting = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let held: usize = waiting.values().map(|(_, bytes)| bytes.len()).sum();
        if held + bytes.len() > WAITING_BYTES {
            return Err(DraftError::TooMany);
        }
        let key = Uuid::new_v4().to_string();
        waiting.insert(key.clone(), (media_type, bytes));
        Ok(key)
    }

    /// Copies of the images under `keys`, still kept here until `forget`, so
    /// a refused Task can be added again with the same images.
    pub fn take(&self, keys: &[String]) -> Result<Vec<DraftImage>, DraftError> {
        let waiting = self.0.lock().unwrap_or_else(|e| e.into_inner());
        keys.iter()
            .map(|key| {
                let (media_type, bytes) = waiting.get(key).ok_or(DraftError::Gone)?;
                Ok(DraftImage {
                    key: key.clone(),
                    media_type: media_type.clone(),
                    bytes: bytes.clone(),
                })
            })
            .collect()
    }

    /// Lets go of every waiting image: the window's page loaded afresh (a
    /// restore reloads it), so no draft names them any more.
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Lets go of images once their Task is added.
    pub fn forget(&self, keys: &[String]) {
        let mut waiting = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for key in keys {
            waiting.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];

    #[test]
    fn a_staged_image_is_taken_until_forgotten() {
        let drafts = DraftImages::default();
        let key = drafts.stage("image/png".into(), PNG.to_vec()).unwrap();
        let taken = drafts.take(std::slice::from_ref(&key)).unwrap();
        assert_eq!(
            (taken[0].key.as_str(), taken[0].bytes.as_slice()),
            (key.as_str(), PNG)
        );
        // Still there for a retry after a refused Task.
        assert!(drafts.take(std::slice::from_ref(&key)).is_ok());
        drafts.forget(std::slice::from_ref(&key));
        assert!(matches!(drafts.take(&[key]), Err(DraftError::Gone)));
    }

    #[test]
    fn a_fresh_page_lets_go_of_every_waiting_image() {
        let drafts = DraftImages::default();
        let key = drafts.stage("image/png".into(), PNG.to_vec()).unwrap();
        drafts.clear();
        assert!(matches!(drafts.take(&[key]), Err(DraftError::Gone)));
    }

    #[test]
    fn a_refused_image_is_not_staged() {
        let drafts = DraftImages::default();
        assert!(matches!(
            drafts.stage("image/svg+xml".into(), b"<svg/>".to_vec()),
            Err(DraftError::Refused(_))
        ));
        assert!(matches!(
            drafts.stage("image/png".into(), b"not a png".to_vec()),
            Err(DraftError::Refused(_))
        ));
    }

    #[test]
    fn past_the_limit_the_task_must_be_added_first() {
        let drafts = DraftImages::default();
        let mut big = PNG.to_vec();
        big.resize(10 * 1024 * 1024, 0);
        for _ in 0..20 {
            drafts.stage("image/png".into(), big.clone()).unwrap();
        }
        assert!(matches!(
            drafts.stage("image/png".into(), PNG.to_vec()),
            Err(DraftError::TooMany)
        ));
    }
}
