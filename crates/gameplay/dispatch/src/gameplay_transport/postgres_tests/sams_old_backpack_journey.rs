use super::TestResult;

#[test]
fn sams_old_backpack_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "sams-old-backpack",
        super::sams_old_backpack_journey_fixtures::journey,
    )
}
