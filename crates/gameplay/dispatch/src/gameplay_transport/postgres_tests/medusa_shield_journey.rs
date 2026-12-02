//! Drefia's source guardians, expertise door and the complete native shield cache.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn medusa_shield_from_drefia_guardians_through_the_full_cache() -> TestResult {
    classic_quest_native_fixtures::run("medusa-shield-journey")
}
