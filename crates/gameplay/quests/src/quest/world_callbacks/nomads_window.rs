//! Chosen Nomads Land s4: the two-stack arrangement proves personal progress.
//! TibiaWiki BR Arito's Task Quest:115-117 supplies the two-crate/amphora variant.
//! Crystal 201189f data/items/items.xml:5020-5024,6245-6247 identifies both Items.
use super::{Callback, WorldRequirement, witness};

pub(super) const KEY: &str = witness::WINDOW_KEY;

pub(super) fn requirements() -> Vec<WorldRequirement> {
    witness::WINDOW
        .get(KEY)
        .map(|row| row.world_requirements.clone())
        .unwrap_or_default()
}

pub(super) fn callback() -> Result<Callback, String> {
    witness::WINDOW
        .get(KEY)
        .cloned()
        .ok_or_else(|| "invalid Nomads window".into())
}

pub(super) fn exact(callback_: &Callback) -> bool {
    witness::WINDOW.get(KEY) == Some(callback_)
}

/// Both strictly admitted arrangements earn the same window completion proof.
pub fn alternate_completion_receipt(
    quest: &str,
    transition: &str,
    track: &str,
    value: i64,
) -> Option<&'static str> {
    let window = witness::WINDOW.get(KEY)?;
    let [proof] = window.storage.as_slice() else {
        return None;
    };
    (quest == window.quest
        && transition == witness::ALTERNATE_WINDOW
        && track == proof.track
        && value == proof.set)
        .then_some(KEY)
}

#[cfg(test)]
#[path = "nomads_window_tests.rs"]
mod tests;
