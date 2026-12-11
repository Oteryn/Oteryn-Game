//! Demona access, the Twinkiller parchment and both unique rewards in one character.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn crystal_wand_from_demona_gate_through_parchment_and_rewards() -> TestResult {
    classic_quest_native_fixtures::run("crystal-wand-journey")
}
