//! Reward-access journeys of the Q6 quests through the pinned World and durable claims.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn six_rubies_hole_descent_to_claim_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("q6-six-rubies")
}

#[test]
fn spike_sword_cave_access_to_claim_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("q6-spike-sword")
}

#[test]
fn stealth_ring_pyramid_stairs_to_both_coffin_claims_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("q6-stealth-ring")
}

#[test]
fn studded_legs_flower_access_to_claim_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("q6-studded-legs")?;
    super::studded_legs_quest_journey_fixtures::run_journey()
}

#[test]
fn studded_shield_both_palms_access_to_claims_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("q6-studded-shield")
}
