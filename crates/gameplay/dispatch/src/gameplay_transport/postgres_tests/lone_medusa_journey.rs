use super::{
    TestResult,
    lone_medusa_journey_fixtures::{NAME, journey},
};

#[test]
fn lone_medusa_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, journey)?;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}
