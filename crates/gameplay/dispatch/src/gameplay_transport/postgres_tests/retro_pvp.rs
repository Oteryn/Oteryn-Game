use super::TestResult;
use super::pvp_live_fixtures::{RETRO_HARDCORE_CASE, RETRO_OPEN_CASE, scenario};

#[test]
fn retro_hardcore_melee_death_consumes_regular_blessings_without_frags() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(RETRO_HARDCORE_CASE))
}

#[test]
fn retro_open_melee_death_consumes_regular_blessings_and_awards_one_frag() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(RETRO_OPEN_CASE))
}
