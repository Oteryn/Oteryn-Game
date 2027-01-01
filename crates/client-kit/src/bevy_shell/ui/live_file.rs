//! An interface data file that a `live-ui` build reads again when it changes. The file is read
//! on its own thread; the client gets only contents that parsed.
use bevy::prelude::*;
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

/// A checked-in file below `crates/client-kit/src/bevy_shell/ui`. `OTERYN_ASSET_DIR` names the
/// checkout when the client runs on another machine than the one that built it.
#[cfg(feature = "live-ui")]
pub fn checked_in(file: &str) -> PathBuf {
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
}
