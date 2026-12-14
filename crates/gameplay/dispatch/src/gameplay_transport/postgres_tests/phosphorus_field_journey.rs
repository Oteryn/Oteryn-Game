use super::{TestResult, phosphorus_field_fixtures, quest_world_callbacks_fixtures};

#[test]
fn stepping_onto_phosphorus_shimmering_field_cleanses_the_native_scheduled_curse() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        phosphorus_field_fixtures::NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                phosphorus_field_fixtures::NAME,
                phosphorus_field_fixtures::START,
                false,
            )
        },
    )
}
