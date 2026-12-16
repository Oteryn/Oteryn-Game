use super::{TestResult, mimar_encounter_fixtures as mimar};

#[test]
fn only_two_fully_charged_native_cannons_expose_the_foreman() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(mimar::NAME, 256 << 20, || {
        super::quest_world_callbacks_fixtures::scenario(mimar::NAME, mimar::START, false)
    })
}
