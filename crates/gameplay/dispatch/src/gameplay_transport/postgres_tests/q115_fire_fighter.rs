//! Native Magma Bubble death and durable appearance entitlements.
use super::{TestResult, srvenc_source_deaths_fixtures};

#[test]
fn q115_magma_bubble_grants_base_to_damagers_once() -> TestResult {
    srvenc_source_deaths_fixtures::scenario("q115_fire_fighter", "magma_bubble")
}

#[test]
fn q115_magma_bubble_rowless_grant_rolls_back_and_retries() -> TestResult {
    srvenc_source_deaths_fixtures::scenario("q115_fire_fighter_rowless_atomic", "magma_bubble")
}

#[test]
fn q115_magma_bubble_base_opens_both_native_addon_actions() -> TestResult {
    super::qengine_rewards_fixtures::scenario("qengine-rewards-l12-fire-fighter-boss-story")
}
