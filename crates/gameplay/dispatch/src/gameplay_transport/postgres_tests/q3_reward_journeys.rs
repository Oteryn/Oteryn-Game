use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn iron_hammer_reward_access() -> TestResult {
    classic_quest_native_fixtures::run("q3-iron-hammer")
}

#[test]
fn iron_ore_reward_access() -> TestResult {
    classic_quest_native_fixtures::run("q3-iron-ore")
}

#[test]
fn isle_of_the_mists_reward_access() -> TestResult {
    classic_quest_native_fixtures::run("q3-isle-of-the-mists")
}

#[test]
fn knight_outfits_reward_access() -> TestResult {
    classic_quest_native_fixtures::run("q3-knight-outfits")
}

#[test]
fn lone_medusa_reward_access() -> TestResult {
    classic_quest_native_fixtures::run("q3-lone-medusa")
}
