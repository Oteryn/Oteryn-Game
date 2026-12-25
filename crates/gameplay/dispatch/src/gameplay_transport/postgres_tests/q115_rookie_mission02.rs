//! Rookie Guard mission 02 through Vascalir's dialogue and the barn stone pile.
use super::TestResult;
use super::q115_rookie_mission02_fixtures::scenario;

#[test]
fn q115_rookie_mission02_accepts_yes_after_the_offer() -> TestResult {
    scenario("opening")
}

#[test]
fn q115_rookie_mission02_accepts_yes_to_open_the_offer() -> TestResult {
    scenario("opening_yes")
}

#[test]
fn q115_rookie_mission02_level_six_cannot_open_or_confirm() -> TestResult {
    scenario("level")
}

#[test]
fn q115_rookie_mission02_report_requires_yes() -> TestResult {
    scenario("report")
}

#[test]
fn q115_rookie_mission02_pile_use_mints_a_carried_stone() -> TestResult {
    scenario("pile")
}

#[test]
fn q115_rookie_mission02_waits_for_revision_without_holding_the_spell_lane() -> TestResult {
    scenario("revision_wait")
}

#[test]
fn q115_rookie_mission02_snapshot_wait_leaves_channel_runtime_free() -> TestResult {
    scenario("snapshot_wait")
}
