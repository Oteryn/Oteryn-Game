//! `OTERYN_UI_THEME`: a theme file that replaces the embedded one and is read again when it
//! changes.
use super::{paint::Palette, sheet::Sheet};
use bevy::prelude::*;
use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

const VARIABLE: &str = "OTERYN_UI_THEME";
const MAX_BYTES: u64 = 64 * 1024;
const POLL: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Slot(Mutex<Option<Sheet>>);
#[derive(Resource, Default)]
pub(super) struct Inbox(Arc<Slot>);

struct Reader {
    path: PathBuf,
    last: Option<Result<String, String>>,
}
impl Reader {
    fn new(path: PathBuf) -> Self {
        Self { path, last: None }
    }
    fn read(&self) -> Result<String, String> {
        let mut raw = String::new();
        std::fs::File::open(&self.path)
            .and_then(|file| file.take(MAX_BYTES + 1).read_to_string(&mut raw))
            .map_err(|error| error.to_string())?;
        if raw.len() as u64 > MAX_BYTES {
            return Err("the file is larger than 64 KiB".into());
        }
        Ok(raw)
    }
    /// The new content, or `None` while the file is unchanged since the last call.
    fn poll(&mut self) -> Option<Result<Sheet, String>> {
        let read = self.read();
        if self.last.as_ref() == Some(&read) {
            return None;
        }
        let sheet = match &read {
            Ok(raw) => Sheet::parse(raw),
            Err(error) => Err(error.clone()),
        };
        self.last = Some(read);
        Some(sheet)
    }
    fn deliver(&mut self, slot: &Slot) {
        match self.poll() {
            Some(Ok(sheet)) => {
                if let Ok(mut next) = slot.0.lock() {
                    *next = Some(sheet);
                }
            }
            Some(Err(error)) => warn!(
                "Invalid theme file {}, keeping the last valid theme: {error}",
                self.path.display()
            ),
            None => {}
        }
    }
}

pub(super) fn install(app: &mut App) {
    let Some(path) = std::env::var_os(VARIABLE).map(PathBuf::from) else {
        return;
    };
    if path.is_absolute() {
        watch(app, path);
    } else {
        warn!("{VARIABLE} must be an absolute path, using the built-in theme");
    }
}

fn watch(app: &mut App, path: PathBuf) {
    let inbox = Inbox::default();
    let slot = Arc::downgrade(&inbox.0);
    let worker = std::thread::Builder::new()
        .name("ui-theme".into())
        .spawn(move || {
            let mut reader = Reader::new(path);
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
        Err(error) => warn!("Cannot watch the theme file: {error}"),
    }
}

pub(super) fn receive(inbox: Option<Res<Inbox>>, mut palette: ResMut<Palette>) {
    if let Some(inbox) = inbox
        && let Ok(mut slot) = inbox.0.0.try_lock()
        && let Some(next) = slot.take()
        && *palette.sheet != next
    {
        palette.sheet = Arc::new(next);
    }
}

#[cfg(test)]
mod tests;
