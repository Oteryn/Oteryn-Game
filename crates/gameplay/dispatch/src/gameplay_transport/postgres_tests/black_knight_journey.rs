//! One claimant earns the source key, crosses the gates and clears the chamber.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn black_knight_from_source_key_through_both_crown_rewards() -> TestResult {
    classic_quest_native_fixtures::run("black-knight-journey")
}
