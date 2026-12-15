use super::{TestResult, gravedigger_amphora_fixtures as drefia};

#[test]
fn gravedigger_amphora_roll_and_heart_grant_share_a_fenced_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(drefia::NAME, || {
        super::quest_world_callbacks_fixtures::scenario(drefia::NAME, drefia::AT, false)
    })
}
