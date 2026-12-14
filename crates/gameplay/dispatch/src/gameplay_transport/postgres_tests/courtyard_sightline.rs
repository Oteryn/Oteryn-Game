use super::TestResult;

#[test]
fn courtyard_sightline_pinned_step_use_journal_and_replay_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("courtyard-sightline", || {
        super::quest_world_callbacks_fixtures::scenario(
            super::courtyard_sightline_fixtures::NAME,
            super::courtyard_sightline_fixtures::NOTICE,
            false,
        )
    })
}
