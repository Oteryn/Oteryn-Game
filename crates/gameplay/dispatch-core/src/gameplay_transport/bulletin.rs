//! Core part of `gameplay_transport::bulletin`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_node_files::secure_file::FileClass;
use oteryn_gameplay_node_files::secure_file::FileError;
use oteryn_gameplay_node_files::secure_file::effective_uid;
use oteryn_gameplay_node_files::secure_file::open_read_directory;
use oteryn_gameplay_node_files::secure_file::read_in;
use serde_json::Value;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::Semaphore;

pub struct BulletinSource {
    pub parent: PathBuf,
    pub directory: Arc<OnceLock<OwnedFd>>,
    name: String,
    owner: u32,
    reads: Arc<Semaphore>,
}

impl BulletinSource {
    pub fn new(path: PathBuf) -> Result<Self, FileError> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(FileError::InvalidPath)?
            .to_owned();
        let parent = path.parent().ok_or(FileError::InvalidPath)?;
        let parent = if parent.is_absolute() {
            parent.to_owned()
        } else {
            std::env::current_dir()
                .map_err(|_| FileError::Unavailable)?
                .join(parent)
        };
        Ok(Self {
            parent,
            directory: Arc::new(OnceLock::new()),
            name,
            owner: effective_uid(),
            reads: Arc::new(Semaphore::new(1)),
        })
    }
    /// At most one blocking file read per source, even if the filesystem stalls.
    pub async fn load(&self) -> Option<String> {
        let permit = self.reads.clone().try_acquire_owned().ok()?;
        let directory = self.directory.clone();
        let parent = self.parent.clone();
        let name = self.name.clone();
        let owner = self.owner;
        tokio::time::timeout(
            Duration::from_millis(200),
            oteryn_task_supervisor::spawn_blocking_lifecycle_supervised(
                "bulletin_load",
                None,
                move || {
                    let _permit = permit;
                    // The single permit covers directory acquisition too. Only a
                    // successful open is pinned. A missing directory can appear later.
                    if directory.get().is_none() {
                        directory
                            .set(open_read_directory(&parent, owner).ok()?)
                            .ok()?;
                    }
                    let bytes = read_in(
                        directory.get()?,
                        &name,
                        FileClass::Trusted,
                        owner,
                        oteryn_protocol_oteryn::bulletin::MAX_DOCUMENT_BYTES,
                    )
                    .ok()?;
                    let document = String::from_utf8(bytes).ok()?;
                    valid(&document).then_some(document)
                },
            ),
        )
        .await
        .ok()?
        .ok()?
    }
}

fn keys(value: &Value, expected: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == expected.len() && expected.iter().all(|key| object.contains_key(*key))
    })
}

fn article(item: &Value) -> bool {
    ["title", "body"].iter().all(|key| {
        item[*key].as_str().is_some_and(|text| {
            !text.trim().is_empty() && text.len() <= 4096 && !text.contains('\0')
        })
    })
}

fn valid(document: &str) -> bool {
    if document.len() > oteryn_protocol_oteryn::bulletin::MAX_DOCUMENT_BYTES {
        return false;
    }
    let Ok(root) = serde_json::from_str::<Value>(document) else {
        return false;
    };
    if !keys(&root, &["news", "events"]) {
        return false;
    }
    let (Some(news), Some(events)) = (root["news"].as_array(), root["events"].as_array()) else {
        return false;
    };
    if news.len() > 64
        || events.len() > 64
        || news
            .iter()
            .any(|item| !keys(item, &["title", "body"]) || !article(item))
    {
        return false;
    }
    events.iter().all(|item| {
        if !keys(item, &["year", "month", "day", "title", "body"]) || !article(item) {
            return false;
        }
        let (Some(year), Some(month), Some(day)) = (
            item["year"].as_u64(),
            item["month"].as_u64(),
            item["day"].as_u64(),
        ) else {
            return false;
        };
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if year.is_multiple_of(4)
                && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            _ => 0,
        };
        (1..=9999).contains(&year) && day > 0 && day <= days
    })
}
