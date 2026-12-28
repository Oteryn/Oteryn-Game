//! Core part of `gameplay_transport::world_respawns::raven_herb`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

pub fn bush() -> Position {
    let (x, y, floor) = RAVEN_HERB.bush;
    Position { x, y, floor }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RavenHerb<'a> {
    pub bush: (u16, u16, i8),
    pub appearance: u16,
    pub big_plants: u16,
    pub harvest: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static RAVEN_HERB: std::sync::LazyLock<RavenHerb<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/raven-herb-bush.json"
    ))
    .expect("invalid raven-herb-bush content")
});

#[test]
fn loads_raven_herb() {
    assert!(RAVEN_HERB.appearance > 0);
}

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    callback.key == RAVEN_HERB.harvest && position == bush() && appearance == RAVEN_HERB.appearance
}
