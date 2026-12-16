use super::TestResult;
use super::qh_authored_cases_fixtures::small_ruby::{FIELD, NAME};

#[test]
fn small_ruby_fire_field_is_personal_and_survives_reload() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
        super::quest_world_callbacks_fixtures::scenario(NAME, FIELD, false)
    })
}
