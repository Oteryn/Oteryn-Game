//! Chosen Oteryn s4 USE binding, not an assertion of donor Lua behavior.
//! The three-crate/amphora rule is the pinned Nomads Land walkthrough. The exact
//! window, clear staging tiles and loose objects are checked against the current
//! B3 World Project; evidence lives in docs/reference/content-prep/qmech/nomads-land-window.json.
use super::Callback;

pub(super) fn callback() -> Result<Callback, String> {
    let [window] = super::parse(PROFILE)?
        .try_into()
        .map_err(|_| "expected one Nomads Land window")?;
    Ok(window)
}

const PROFILE: &str = include_str!("../../../../../../content/quests/nomads-land-window.json");

#[cfg(test)]
#[path = "nomads_land_tests.rs"]
mod tests;
