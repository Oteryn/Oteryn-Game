use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn fanfare_runs_from_the_carlin_key_through_the_crypt_to_the_reward() -> TestResult {
    classic_quest_native_fixtures::run("fanfare-journey")
}
