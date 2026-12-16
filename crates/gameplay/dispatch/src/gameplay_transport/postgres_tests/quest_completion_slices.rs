use super::{TestResult, qengine_rewards_fixtures};

const BAT: &str = "qengine-rewards-quest-slice-bloody-tusks";
const DREAM: &str = "qengine-rewards-quest-slice-l11-dream-courts";
const FERAL: &str = "qengine-rewards-quest-slice-feral-trappers";
const INKWING: &str = "qengine-rewards-quest-slice-inkwing";
const MEAD: &str = "qengine-rewards-quest-slice-waterskin";

#[test]
fn bloody_tusks_greeting_starts_into_the_grave() -> TestResult {
    qengine_rewards_fixtures::scenario(BAT)
}

#[test]
fn dream_courts_summer_oath_and_nightmare_beast_credit() -> TestResult {
    qengine_rewards_fixtures::scenario(DREAM)
}

#[test]
fn feral_trappers_crocodiles_advance_only_at_the_goal() -> TestResult {
    qengine_rewards_fixtures::scenario(FERAL)
}

#[test]
fn inkwing_death_credits_an_active_investigation_once() -> TestResult {
    qengine_rewards_fixtures::scenario(INKWING)
}

#[test]
fn lurik_opens_the_mines_after_reviewing_the_crystal() -> TestResult {
    qengine_rewards_fixtures::scenario(MEAD)
}
