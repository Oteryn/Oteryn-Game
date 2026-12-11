use super::TestResult;

#[test]
fn lantern_standard_pinned_npc_walk_report_and_rejoin_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("lantern-standard", || {
        super::quest_world_callbacks_fixtures::scenario(
            super::lantern_standard_fixtures::NAME,
            super::lantern_standard_fixtures::INSPECTION,
            false,
        )
    })
}
