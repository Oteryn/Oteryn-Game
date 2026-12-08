use super::{TestResult, quest_world_callbacks_fixtures, thalassara_light_fixtures};

#[test]
fn only_eight_living_petrified_fanatics_on_their_ornamented_floors_open_phosphorus_access()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        thalassara_light_fixtures::NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                thalassara_light_fixtures::NAME,
                thalassara_light_fixtures::START,
                false,
            )
        },
    )
}
