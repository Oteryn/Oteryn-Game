use super::TestResult;

#[test]
fn minotaur_leather_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "minotaur-leather",
        super::minotaur_leather_journey_fixtures::journey,
    )?;
    println!("POSTGRES_CASE_COMPLETED minotaur_leather_full_journey");
    Ok(())
}
