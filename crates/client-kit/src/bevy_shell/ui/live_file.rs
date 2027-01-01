//! An interface data file, or one section of `ui.json`, that a `live-ui` build reads again when it
//! changes. It is read on its own thread; the client gets only contents that parsed.
use super::one_file::{self, Section};
use bevy::prelude::*;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const MAX_BYTES: u64 = 4 << 20;
#[cfg(feature = "live-ui")]
pub const POLL: std::time::Duration = std::time::Duration::from_millis(250);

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

/// A whole file, or one section of the configuration file.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub section: Option<Section>,
}
impl From<PathBuf> for Source {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            section: None,
        }
    }
}

/// Why there is no content. A mistake of the whole configuration file concerns every reader of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    text: String,
    whole: bool,
}
/// The mistake of a configuration file that was reported last, so that only one reader does it.
static REPORTED: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

pub struct Reader<T> {
    source: Source,
    parse: fn(&str) -> Result<T, String>,
    last: Option<Result<String, Mistake>>,
}

pub fn read_bounded(path: &Path) -> Result<String, String> {
    let mut raw = String::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_string(&mut raw))
        .map_err(|error| error.to_string())?;
    if raw.len() as u64 > MAX_BYTES {
        return Err("the file is larger than 4 MiB".into());
    }
    Ok(raw)
}

impl<T> Reader<T> {
    pub fn new(source: impl Into<Source>, parse: fn(&str) -> Result<T, String>) -> Self {
        Self {
            source: source.into(),
            parse,
            last: None,
        }
    }
    /// The text of the file or of the section; a section that the file leaves out is the compiled
    /// one.
    fn read(&self) -> Result<String, Mistake> {
        let whole = |text| Mistake { text, whole: true };
        let raw = read_bounded(&self.source.path).map_err(whole)?;
        let Some(section) = self.source.section else {
            return Ok(raw);
        };
        let place = section.place(&raw).map_err(whole)?;
        if let Ok(mut reported) = REPORTED.lock()
            && reported
                .as_ref()
                .is_some_and(|(path, _)| *path == self.source.path)
        {
            *reported = None;
        }
        Ok(place
            .and_then(|place| raw.get(place))
            .unwrap_or(section.compiled())
            .to_owned())
    }
    /// The new content, or `None` while the file or section is unchanged since the last call.
    pub fn poll(&mut self) -> Option<Result<T, Mistake>> {
        let read = self.read();
        if self.last.as_ref() == Some(&read) {
            return None;
        }
        let parsed = match &read {
            Ok(raw) => (self.parse)(raw).map_err(|text| Mistake { text, whole: false }),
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
            Some(Err(error)) => self.report(&error),
            None => {}
        }
    }
    fn report(&self, error: &Mistake) {
        let path = self.source.path.display();
        let text = &error.text;
        match self.source.section {
            Some(section) if !error.whole => warn!(
                "Invalid section `{}` of {path}, keeping its last valid content (lines count from \
                 the start of the section): {text}",
                section.name()
            ),
            section => {
                if section.is_some()
                    && let Ok(mut reported) = REPORTED.lock()
                {
                    let now = Some((self.source.path.clone(), text.clone()));
                    if *reported == now {
                        return;
                    }
                    *reported = now;
                }
                warn!("Invalid interface file {path}, keeping the last valid one: {text}");
            }
        }
    }
}

/// The configuration file in a plain folder. It is written there when the folder has none; one
/// that exists is never touched.
fn in_folder(folder: &Path) -> PathBuf {
    let path = folder.join(one_file::NAME);
    if let Err(error) = provide(&path, || one_file::compose(folder)) {
        warn!("Cannot write {}: {error}", path.display());
    }
    path
}

/// Writes a file that is missing, and its folder; one that exists is never touched.
pub fn provide(path: &Path, text: impl FnOnce() -> String) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    if path.try_exists()? {
        return Ok(());
    }
    let text = text();
    let mut file = match std::fs::File::create_new(path) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        file => file?,
    };
    let written = std::io::Write::write_all(&mut file, text.as_bytes());
    if written.is_err() {
        // Half a file would stay invalid for good.
        drop(file);
        std::fs::remove_file(path)?;
    }
    written
}

/// The folder of the player's own configuration file, apart from any checkout.
#[cfg(feature = "live-ui")]
pub fn own_folder() -> Option<PathBuf> {
    std::env::var_os("OTERYN_UI_DIR")
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
}

/// The section to follow: in the file of `OTERYN_UI_DIR`, and without it in the checked-in one.
/// `OTERYN_ASSET_DIR` names the checkout when the client runs on another machine than the one
/// that built it.
#[cfg(feature = "live-ui")]
pub fn source(section: Section) -> Source {
    let path = match own_folder() {
        Some(folder) => in_folder(&folder),
        None => std::env::var_os("OTERYN_ASSET_DIR")
            .map(|root| PathBuf::from(root).join("crates/client-kit"))
            .filter(|folder| folder.is_dir())
            .unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())
            .join("src/bevy_shell/ui")
            .join(one_file::NAME),
    };
    Source {
        path,
        section: Some(section),
    }
}

#[cfg(feature = "live-ui")]
pub fn watch<T: Send + 'static>(
    app: &mut App,
    thread: &str,
    source: Source,
    parse: fn(&str) -> Result<T, String>,
) {
    let inbox = Inbox(Arc::new(Mutex::new(None)));
    let slot = Arc::downgrade(&inbox.0);
    let worker = std::thread::Builder::new()
        .name(thread.into())
        .spawn(move || {
            let mut reader = Reader::new(source, parse);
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
    fn a_plain_folder_gets_the_missing_file_and_keeps_an_edited_one()
    -> Result<(), Box<dyn std::error::Error>> {
        let parent = tempfile::tempdir()?;
        let folder = parent.path().join("ui");
        let path = in_folder(&folder);
        assert_eq!(path, folder.join("ui.json"));
        let written = std::fs::read_to_string(&path)?;
        for section in [
            Section::Sizes,
            Section::Look,
            Section::Windows,
            Section::Icons,
        ] {
            let place = section.place(&written)?.ok_or(section.name())?;
            assert_eq!(written.get(place), Some(section.compiled()));
        }
        std::fs::write(&path, "2")?;
        assert_eq!(in_folder(&folder), path);
        assert_eq!(std::fs::read_to_string(&path)?, "2");
        // A folder that cannot hold the file leaves the client with its compiled values.
        assert!(!in_folder(&path).exists());
        Ok(())
    }

    #[test]
    fn a_mistake_in_one_section_leaves_the_others() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("ui.json");
        let number: fn(&str) -> Result<u32, String> =
            |raw| serde_json::from_str(raw).map_err(|error| error.to_string());
        let reader = |section| {
            let path = path.clone();
            Reader::new(
                Source {
                    path,
                    section: Some(section),
                },
                number,
            )
        };
        let (mut sizes, mut look) = (reader(Section::Sizes), reader(Section::Look));
        std::fs::write(&path, r#"{"sizes": 1, "look": 2}"#)?;
        assert_eq!(sizes.poll(), Some(Ok(1)));
        assert_eq!(look.poll(), Some(Ok(2)));
        std::fs::write(&path, r#"{"sizes": [], "look": 3}"#)?;
        assert!(matches!(sizes.poll(), Some(Err(error)) if !error.whole));
        assert_eq!(look.poll(), Some(Ok(3)));
        // An edit elsewhere is no news for a section.
        std::fs::write(&path, r#"{"sizes": 4, "look": 3}"#)?;
        assert_eq!(sizes.poll(), Some(Ok(4)));
        assert!(look.poll().is_none());
        // A file that cannot be read as a whole changes nothing.
        std::fs::write(&path, r#"{"sizes": 5, "look": 6"#)?;
        assert!(matches!(sizes.poll(), Some(Err(error)) if error.whole));
        assert!(matches!(look.poll(), Some(Err(error)) if error.whole));
        assert!(look.poll().is_none());
        Ok(())
    }
}
