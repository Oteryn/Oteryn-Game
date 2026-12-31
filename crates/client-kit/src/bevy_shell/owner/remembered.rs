//! What a character left set in its game windows, kept beside the client preferences file.
use super::HostOwner;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_BYTES: u64 = 256 * 1024;

type Values = BTreeMap<String, Value>;
const RETRY: Duration = Duration::from_secs(5);

/// How a write gets the file. A frame of the game takes it only when no other client writes it,
/// and tries again later; the end of the game waits for it.
type Lock = fn(&Path) -> io::Result<std::fs::File>;

/// The values of one character.
#[derive(Default)]
struct Kept {
    path: Option<PathBuf>,
    /// The values of the file; `None` until it could be read.
    saved: Option<Values>,
    /// The values the file does not have yet.
    unsaved: Values,
}

impl Kept {
    /// Reads the file unless that is done. One that cannot be read now is read again later.
    fn load(&mut self) {
        if self.saved.is_none() {
            self.saved = match self.path.as_deref().map(load) {
                None => Some(Values::new()),
                Some(Ok(values)) => Some(values),
                // A damaged file has no values.
                Some(Err(error)) if error.kind() == io::ErrorKind::InvalidData => {
                    Some(Values::new())
                }
                Some(Err(_)) => None,
            };
        }
    }
    fn get(&self, name: &str) -> Option<&Value> {
        self.unsaved
            .get(name)
            .or_else(|| self.saved.as_ref()?.get(name))
    }
    /// Writes the unsaved values into the file as it is now, so the values of another
    /// client stay. They wait for the next try when that fails.
    fn save(&mut self, lock: Lock) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let _lock = lock(path)?;
        let mut latest = match load(path) {
            Ok(latest) => latest,
            // A damaged file gets the values known here.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                self.saved.clone().unwrap_or_default()
            }
            Err(error) => return Err(error),
        };
        latest.extend(
            self.unsaved
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        crate::atomic_file::replace(path, &serde_json::to_vec_pretty(&latest)?, false)?;
        self.saved = Some(latest);
        self.unsaved.clear();
        Ok(())
    }
}

/// The values of each character played in this run, read from its file at the first use.
#[derive(Default)]
pub(super) struct Remembered {
    characters: RefCell<BTreeMap<[u8; 16], Kept>>,
    retry_at: Cell<Option<Instant>>,
}

impl Remembered {
    /// Tries the writes that failed again. Returns whether some still wait.
    pub(super) fn retry(&self) -> bool {
        self.write(crate::atomic_file::lock)
    }
    fn write(&self, lock: Lock) -> bool {
        let Ok(mut characters) = self.characters.try_borrow_mut() else {
            return false;
        };
        let mut waits = false;
        for kept in characters.values_mut() {
            if kept.path.is_some() && !kept.unsaved.is_empty() {
                waits |= kept.save(lock).is_err();
            }
        }
        self.retry_at.set(waits.then(|| Instant::now() + RETRY));
        waits
    }
    pub(super) fn poll(&self) {
        if self.retry_at.get().is_some_and(|at| Instant::now() >= at) {
            self.write(crate::atomic_file::try_lock);
        }
    }
}

/// A missing file is a character that has changed nothing yet.
fn load(path: &Path) -> io::Result<Values> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES).read_to_end(&mut bytes)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

impl HostOwner {
    fn remembered_path(&self) -> Option<PathBuf> {
        self.dock_layout_path()
            .map(|path| path.with_extension("windows.json"))
    }
    /// The values of the character in play; `None` without one.
    fn with_remembered<T>(&self, read: impl FnOnce(&mut Kept) -> T) -> Option<T> {
        let character = self.scope.character?;
        let mut characters = self.remembered.characters.try_borrow_mut().ok()?;
        let kept = characters.entry(character).or_insert_with(|| Kept {
            path: self.remembered_path(),
            ..Default::default()
        });
        kept.load();
        Some(read(kept))
    }
    /// What this character last set under the name.
    pub fn recall<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        self.with_remembered(|kept| {
            let value = kept.get(name)?.clone();
            serde_json::from_value(value).ok()
        })
        .flatten()
    }
    /// Keeps the value for the character's next session; an unchanged value writes nothing.
    pub fn remember(&self, name: &str, value: &impl Serialize) {
        let Ok(value) = serde_json::to_value(value) else {
            return;
        };
        let saved = self.with_remembered(|kept| {
            if kept.get(name) == Some(&value) {
                return Ok(());
            }
            kept.unsaved.insert(name.to_owned(), value);
            kept.save(crate::atomic_file::try_lock)
        });
        if let Some(Err(error)) = saved {
            self.remembered.retry_at.set(Some(Instant::now() + RETRY));
            // Another client writes the file now; the next try comes soon.
            if error.kind() != io::ErrorKind::WouldBlock {
                eprintln!("Could not save the character's window settings: {error}");
            }
        }
    }
}

#[cfg(test)]
#[test]
fn each_character_gets_its_own_values_back() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let (first, second) = (Some([1; 16]), Some([2; 16]));
    let mut owner = HostOwner::new(Some(path.clone()))?;
    owner.remember("tracker", &true);
    assert_eq!(
        owner.recall::<bool>("tracker"),
        None,
        "no character is known"
    );
    owner.enter_character(first);
    owner.remember("tracker", &true);
    owner.enter_character(second);
    assert_eq!(owner.recall::<bool>("tracker"), None);
    owner.remember("tracker", &false);
    let mut owner = HostOwner::new(Some(path))?;
    owner.enter_character(first);
    assert_eq!(owner.recall::<bool>("tracker"), Some(true));
    assert_eq!(
        owner.recall::<Vec<u8>>("tracker"),
        None,
        "another kind of value"
    );
    owner.enter_character(second);
    assert_eq!(owner.recall::<bool>("tracker"), Some(false));
    Ok(())
}

#[cfg(test)]
#[test]
fn two_clients_of_one_character_keep_the_values_of_both() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let open = || -> Result<HostOwner, Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(Some(path.clone()))?;
        owner.enter_character(Some([1; 16]));
        Ok(owner)
    };
    let (first, second) = (open()?, open()?);
    assert_eq!(second.recall::<bool>("tracker"), None);
    first.remember("tracker", &true);
    second.remember("sort", &3_u8);
    first.remember("filter", &"rats");
    let next = open()?;
    assert_eq!(next.recall::<bool>("tracker"), Some(true));
    assert_eq!(next.recall::<u8>("sort"), Some(3));
    assert_eq!(next.recall::<String>("filter").as_deref(), Some("rats"));
    Ok(())
}

/// A folder in the place of the file cannot be read or replaced as a file.
#[cfg(test)]
#[test]
fn an_unreadable_file_keeps_its_values_and_gets_the_change_later()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let open = || -> Result<HostOwner, Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(Some(path.clone()))?;
        owner.enter_character(Some([1; 16]));
        Ok(owner)
    };
    let owner = open()?;
    owner.remember("tracker", &true);
    let file = owner.remembered_path().ok_or("no file")?;
    let aside = folder.path().join("aside");
    std::fs::rename(&file, &aside)?;
    std::fs::create_dir(&file)?;

    let owner = open()?;
    assert_eq!(owner.recall::<bool>("tracker"), None);
    owner.remember("sort", &3_u8);
    assert_eq!(owner.recall::<u8>("sort"), Some(3));
    assert!(owner.remembered.retry(), "the write still waits");

    std::fs::remove_dir(&file)?;
    std::fs::rename(&aside, &file)?;
    assert_eq!(
        owner.recall::<bool>("tracker"),
        Some(true),
        "the file is read again"
    );
    assert!(!owner.remembered.retry(), "the write is done");
    let next = open()?;
    assert_eq!(next.recall::<u8>("sort"), Some(3));
    assert_eq!(next.recall::<bool>("tracker"), Some(true));
    Ok(())
}

/// Another client that writes the file holds no frame of this one back; the change stays and
/// goes out later.
#[cfg(test)]
#[test]
fn a_file_that_another_client_writes_does_not_stop_the_game()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let open = || -> Result<HostOwner, Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(Some(path.clone()))?;
        owner.enter_character(Some([1; 16]));
        Ok(owner)
    };
    let owner = open()?;
    let file = owner.remembered_path().ok_or("no file")?;
    let other = crate::atomic_file::lock(&file)?;
    let started = Instant::now();
    owner.remember("tracker", &true);
    owner.remembered.retry_at.set(Some(started));
    owner.remembered.poll();
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the game waited for the file"
    );
    assert_eq!(owner.recall::<bool>("tracker"), Some(true));
    assert!(
        owner.remembered.retry_at.get().is_some(),
        "it is tried again"
    );
    drop(other);
    owner.remembered.retry_at.set(Some(started));
    owner.remembered.poll();
    assert_eq!(open()?.recall::<bool>("tracker"), Some(true));
    Ok(())
}
