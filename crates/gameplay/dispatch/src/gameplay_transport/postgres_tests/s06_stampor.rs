//! Live NPC dispatch coverage for the Stampor hand-in.
use super::TestResult;

#[test]
fn stampor_npc_handin_is_atomic_and_cannot_charge_twice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario("qengine-rewards-stampor")
}
