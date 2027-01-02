//! Core part of `gameplay_transport::quest_callbacks::annihilator`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_quests::quest::world_callbacks::Position;

// Tibia Fandom's The Annihilator Quest/Spoiler specifies ten minutes and the
// reward room. The native map's clear tile two squares east of its arena door
// provides a shared landing. Crystal's daily lever stays spent.

pub fn reward_room() -> Position {
    let (x, y, floor) = ANNIHILATOR_EXIT.reward_room;
    Position { x, y, floor }
}

pub fn transfer_after_us() -> u64 {
    ANNIHILATOR_EXIT.transfer_after_us
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnihilatorExit<'a> {
    pub reward_room: (u16, u16, i8),
    pub entry: &'a str,
    pub incomplete: &'a str,
    pub underlevel: &'a str,
    pub claim: &'a str,
    pub transfer_after_us: u64,
    pub effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ANNIHILATOR_EXIT: std::sync::LazyLock<AnnihilatorExit<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/annihilator-exit.json"
        ))
        .expect("invalid annihilator-exit content")
    });

#[test]
fn loads_annihilator_exit() {
    assert!(ANNIHILATOR_EXIT.transfer_after_us > 0);
}
