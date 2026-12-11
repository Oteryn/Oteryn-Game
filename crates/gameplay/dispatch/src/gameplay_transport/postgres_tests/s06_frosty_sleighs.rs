//! Frosty's hand-ins are available during the Winterlight reset window.
use super::TestResult;

#[test]
fn frosty_sleighs_take_one_skull_each_only_during_winterlight() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario("qengine-rewards-frosty-sleighs")
}

#[test]
fn frosty_sleighs_accept_direct_confirmations_and_the_skull_alias() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario("qengine-rewards-frosty-sleighs-legacy-dialogue")
}
