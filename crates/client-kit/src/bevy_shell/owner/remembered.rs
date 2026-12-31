//! What a character left set in its game windows, kept beside the client preferences file.
use super::HostOwner;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 256 * 1024;

type Values = BTreeMap<String, Value>;
/// The values of each character played in this run, read from its file at the first use.
#[derive(Default)]
pub(super) struct Remembered(RefCell<BTreeMap<[u8; 16], Values>>);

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

/// Writes the one value into the file as it is now, so the values of another client stay.
fn save(path: &Path, name: &str, value: Value, values: &mut Values) -> io::Result<()> {
    let _lock = crate::atomic_file::lock(path)?;
    match load(path) {
        Ok(mut latest) => {
            latest.insert(name.to_owned(), value);
            *values = latest;
        }
        // A damaged file gets the values known here.
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {}
        Err(error) => return Err(error),
    }
    crate::atomic_file::replace(path, &serde_json::to_vec_pretty(values)?, false)
}

impl HostOwner {
    fn remembered_path(&self) -> Option<PathBuf> {
        self.dock_layout_path()
            .map(|path| path.with_extension("windows.json"))
    }
    /// The values of the character in play; `None` without one.
    fn with_remembered<T>(&self, read: impl FnOnce(&mut Values) -> T) -> Option<T> {
        let character = self.scope.character?;
        let mut remembered = self.remembered.0.try_borrow_mut().ok()?;
        let values = remembered.entry(character).or_insert_with(|| {
            let saved = self.remembered_path().map(|path| load(&path));
            saved.and_then(Result::ok).unwrap_or_default()
        });
        Some(read(values))
    }
    /// What this character last set under the name.
    pub fn recall<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        self.with_remembered(|values| {
            let value = values.get(name)?.clone();
            serde_json::from_value(value).ok()
        })
        .flatten()
    }
    /// Keeps the value for the character's next session; an unchanged value writes nothing.
    pub fn remember(&self, name: &str, value: &impl Serialize) {
        let Ok(value) = serde_json::to_value(value) else {
            return;
        };
        let path = self.remembered_path();
        let saved = self.with_remembered(|values| {
            if values.get(name) == Some(&value) {
                return Ok(());
            }
            values.insert(name.to_owned(), value.clone());
            match &path {
                Some(path) => save(path, name, value, values),
                None => Ok(()),
            }
        });
        if let Some(Err(error)) = saved {
            eprintln!("Could not save the character's window settings: {error}");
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
