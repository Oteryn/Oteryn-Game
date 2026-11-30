//! Exercises the shared live predicate with a paid NPC outfit exchange.

use super::TestResult;

#[test]
fn postgres_quest_live_progress_guards_gold_and_item_hand_in() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario(super::quest_live_progress_fixtures::CASE)
}
