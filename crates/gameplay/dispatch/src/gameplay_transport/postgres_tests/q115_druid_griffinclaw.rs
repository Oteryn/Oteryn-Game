use super::TestResult;
use super::q115_druid_griffinclaw_fixtures::{AT, NAME};

#[test]
fn druid_griffinclaw_startup_retries_reverts_and_dispatches_selected_container() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        super::quest_world_callbacks_fixtures::scenario(NAME, AT, false)
    })
}
