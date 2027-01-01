//! An interface data file that a `live-ui` build reads again when it changes. The file is read
//! on its own thread; the client gets only contents that parsed.
use bevy::prelude::*;
#[cfg(any(test, feature = "live-ui"))]
use std::path::Path;
use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
};

const MAX_BYTES: u64 = 1 << 20;
#[cfg(feature = "live-ui")]
const POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// The last valid content that the client has not taken yet.
#[derive(Resource)]
pub struct Inbox<T: Send + 'static>(Arc<Mutex<Option<T>>>);

impl<T: Send + 'static> Inbox<T> {
    #[cfg(test)]
    pub fn holding(content: T) -> Self {
        Self(Arc::new(Mutex::new(Some(content))))
    }
    /// Never waits for the reading thread: a busy slot is read on the next frame.
    pub fn take(&self) -> Option<T> {
        self.0.try_lock().ok()?.take()
    }
}

pub struct Reader<T> {
    path: PathBuf,
    parse: fn(&str) -> Result<T, String>,
    last: Option<Result<String, String>>,
}

impl<T> Reader<T> {
    pub fn new(path: PathBuf, parse: fn(&str) -> Result<T, String>) -> Self {
        Self {
            path,
            parse,
            last: None,
        }
    }
    fn read(&self) -> Result<String, String> {
        let mut raw = String::new();
        std::fs::File::open(&self.path)
            .and_then(|file| file.take(MAX_BYTES + 1).read_to_string(&mut raw))
            .map_err(|error| error.to_string())?;
        if raw.len() as u64 > MAX_BYTES {
            return Err("the file is larger than 1 MiB".into());
        }
        Ok(raw)
    }
    /// The new content, or `None` while the file is unchanged since the last call.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        let read = self.read();
        if self.last.as_ref() == Some(&read) {
            return None;
        }
        let parsed = match &read {
            Ok(raw) => (self.parse)(raw),
            Err(error) => Err(error.clone()),
        };
        self.last = Some(read);
        Some(parsed)
    }
    /// Hands a valid content over. An invalid one is reported once and changes nothing.
    pub fn deliver(&mut self, slot: &Mutex<Option<T>>) {
        match self.poll() {
            Some(Ok(content)) => {
                if let Ok(mut next) = slot.lock() {
                    *next = Some(content);
                }
            }
            Some(Err(error)) => warn!(
                "Invalid interface file {}, keeping the last valid one: {error}",
                self.path.display()
            ),
            None => {}
        }
    }
}

/// The edited copy of `file` in a plain folder, by its name alone. The compiled content is
/// written there when the folder has no such file; a file that exists is never touched.
#[cfg(any(test, feature = "live-ui"))]
fn in_folder(folder: &Path, file: &str, compiled: &str) -> PathBuf {
    let path = folder.join(Path::new(file).file_name().unwrap_or(file.as_ref()));
    if let Err(error) = provide(folder, &path, compiled) {
        warn!("Cannot write {}: {error}", path.display());
    }
    path
}

#[cfg(any(test, feature = "live-ui"))]
fn provide(folder: &Path, path: &Path, compiled: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut file = match std::fs::File::create_new(path) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        file => file?,
    };
    let written = std::io::Write::write_all(&mut file, compiled.as_bytes());
    if written.is_err() {
        // Half a file would stay invalid for good.
        drop(file);
        std::fs::remove_file(path)?;
    }
    written
}

/// The file to follow for `file`, a path below `crates/client-kit/src/bevy_shell/ui` whose
/// compiled content is `compiled`. `OTERYN_UI_DIR` names a plain folder with the edited files,
/// apart from any checkout. Without it, the checked-in file is the one; `OTERYN_ASSET_DIR` names
/// the checkout when the client runs on another machine than the one that built it.
#[cfg(feature = "live-ui")]
pub fn source(file: &str, compiled: &str) -> PathBuf {
    if let Some(folder) = std::env::var_os("OTERYN_UI_DIR").filter(|folder| !folder.is_empty()) {
        return in_folder(Path::new(&folder), file, compiled);
    }
    std::env::var_os("OTERYN_ASSET_DIR")
        .map(|root| PathBuf::from(root).join("crates/client-kit"))
        .filter(|folder| folder.is_dir())
        .unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())
        .join("src/bevy_shell/ui")
        .join(file)
}

#[cfg(feature = "live-ui")]
pub fn watch<T: Send + 'static>(
    app: &mut App,
    thread: &str,
    path: PathBuf,
    parse: fn(&str) -> Result<T, String>,
) {
    let inbox = Inbox(Arc::new(Mutex::new(None)));
    let slot = Arc::downgrade(&inbox.0);
    let worker = std::thread::Builder::new()
        .name(thread.into())
        .spawn(move || {
            let mut reader = Reader::new(path, parse);
            while let Some(slot) = slot.upgrade() {
                reader.deliver(&slot);
                drop(slot);
                std::thread::sleep(POLL);
            }
        });
    match worker {
        Ok(_) => {
            app.insert_resource(inbox);
        }
        Err(error) => warn!("Cannot watch an interface file: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invalid_or_missing_file_keeps_the_last_valid_content()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("value.json");
        let mut reader = Reader::<u32>::new(path.clone(), |raw| {
            serde_json::from_str(raw).map_err(|error| error.to_string())
        });
        let inbox = Inbox(Arc::new(Mutex::new(None)));
        reader.deliver(&inbox.0);
        assert_eq!(inbox.take(), None);
        std::fs::write(&path, "7")?;
        reader.deliver(&inbox.0);
        std::fs::write(&path, "broken")?;
        assert!(matches!(reader.poll(), Some(Err(_))));
        assert!(reader.poll().is_none(), "an error is reported once");
        assert_eq!(inbox.take(), Some(7));
        assert_eq!(inbox.take(), None);
        Ok(())
    }

    #[test]
    fn a_plain_folder_gets_the_missing_defaults_and_keeps_the_edited_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let parent = tempfile::tempdir()?;
        let folder = parent.path().join("ui");
        let path = in_folder(&folder, "toolbar/value.json", "1");
        assert_eq!(path, folder.join("value.json"));
        assert_eq!(std::fs::read_to_string(&path)?, "1");
        std::fs::write(&path, "2")?;
        assert_eq!(in_folder(&folder, "toolbar/value.json", "3"), path);
        assert_eq!(std::fs::read_to_string(&path)?, "2");
        // A folder that cannot hold the file leaves the client with its compiled values.
        let blocked = in_folder(&path, "other.json", "1");
        assert!(!blocked.exists());
        Ok(())
    }
}
