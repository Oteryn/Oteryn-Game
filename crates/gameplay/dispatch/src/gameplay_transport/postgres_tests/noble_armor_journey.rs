//! Skjaar's paid quiz is followed by the real crypt door and both source claims.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn noble_armor_from_skjaar_quiz_through_both_crypt_rewards() -> TestResult {
    classic_quest_native_fixtures::run("noble-armor-journey")
}
