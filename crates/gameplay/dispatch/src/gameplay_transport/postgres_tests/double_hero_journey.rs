//! One character claims both Double Hero chests in the Hero Cave.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn double_hero_from_hero_cave_through_both_chests() -> TestResult {
    classic_quest_native_fixtures::run("double-hero-journey")
}
