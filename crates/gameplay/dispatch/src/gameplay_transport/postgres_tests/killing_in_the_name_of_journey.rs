//! The Paw and Fur campaign, including a new admission after the final payout.

use super::TestResult;

#[test]
fn killing_in_the_name_of_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run(
        "killing-in-the-name-of",
        super::grizzly_npc_fixtures::campaign_journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED killing_in_the_name_of_full_journey duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}
