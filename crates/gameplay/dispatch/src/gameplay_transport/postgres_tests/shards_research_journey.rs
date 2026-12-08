use super::{TestResult, quest_world_callbacks_fixtures, shards_research_fixtures};

#[test]
fn marapur_research_and_rakeshs_defeat_lead_to_a_flask_of_blessed_blue_lava() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        shards_research_fixtures::NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                shards_research_fixtures::NAME,
                shards_research_fixtures::START,
                false,
            )
        },
    )
}
