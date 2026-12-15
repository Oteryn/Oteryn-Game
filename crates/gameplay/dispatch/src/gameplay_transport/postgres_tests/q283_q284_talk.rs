//! Production quest TALK through NPC dispatch and durable quest receipts.

use super::TestResult;

#[test]
fn q283_tarun_requires_lost_brother_dispatch_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario("qengine-rewards-q283-tarun")
}

#[test]
fn q284_cheaty_assignment_dispatch_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario("qengine-rewards-q284-cook")
}
