//! A plain USE that starts a script although no callback row takes it: the `use_start` rows of
//! `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables;
use serde::Deserialize;

const MAX_NAMES: usize = 64;

/// The scripts of the callback name `starts` begin when a player uses, without an item, either an
/// object that shows one of `appearances` and that no callback row owns, or an object of the
/// `callbacks` rows while the stored values of the player fit none of them. `starts` is a name
/// for `quest_script` rows only: no callback row has it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UseStart {
    pub key: String,
    #[serde(default)]
    pub appearances: Vec<u16>,
    #[serde(default)]
    pub callbacks: Vec<String>,
    pub starts: String,
    pub sources: Vec<String>,
}

impl UseStart {
    pub(super) fn check(&self) -> Result<(), String> {
        let callback =
            |key: &String| key.starts_with("oteryn:quest-callback/") && super::valid_quest_key(key);
        let valid = self.appearances.is_empty() != self.callbacks.is_empty()
            && self.appearances.len() <= MAX_NAMES
            && !self.appearances.contains(&0)
            && self.callbacks.len() <= MAX_NAMES
            && self.callbacks.iter().all(callback)
            && callback(&self.starts)
            && !self.callbacks.contains(&self.starts)
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid use start {}", self.key))
    }

    /// Two rows for one object would leave the answer to the order of the files.
    pub(super) fn shares_object(&self, other: &Self) -> bool {
        self.appearances
            .iter()
            .any(|shown| other.appearances.contains(shown))
            || self
                .callbacks
                .iter()
                .any(|key| other.callbacks.contains(key))
    }
}

fn rows() -> &'static [UseStart] {
    &mechanic_tables::get().use_starts
}

/// What the USE of an object without a callback row starts.
#[must_use]
pub fn of_object(appearance: u16) -> Option<&'static str> {
    object_start(rows(), appearance)
}

/// What starts when the stored values fit none of these rows of one object.
#[must_use]
pub fn of_missed<'a>(callbacks: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    missed_start(rows(), callbacks)
}

fn object_start(rows: &[UseStart], appearance: u16) -> Option<&str> {
    rows.iter()
        .find(|row| row.appearances.contains(&appearance))
        .map(|row| row.starts.as_str())
}

fn missed_start<'a, 'b>(
    rows: &'a [UseStart],
    callbacks: impl IntoIterator<Item = &'b str>,
) -> Option<&'a str> {
    if rows.is_empty() {
        return None;
    }
    let mut callbacks = callbacks.into_iter();
    let first = callbacks.next()?;
    let row = rows
        .iter()
        .find(|row| row.callbacks.iter().any(|key| key == first))?;
    callbacks
        .all(|key| row.callbacks.iter().any(|own| own == key))
        .then_some(row.starts.as_str())
}

#[cfg(test)]
#[path = "use_starts_tests.rs"]
mod tests;
