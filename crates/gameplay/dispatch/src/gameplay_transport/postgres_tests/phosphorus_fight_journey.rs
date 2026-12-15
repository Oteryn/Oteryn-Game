use super::{TestResult, phosphorus_fight_fixtures, quest_world_callbacks_fixtures};

#[test]
fn phosphorus_rivals_and_rematches_open_waylands_fate_forge() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        phosphorus_fight_fixtures::NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                phosphorus_fight_fixtures::NAME,
                phosphorus_fight_fixtures::START,
                false,
            )
        },
    )
}

#[test]
fn selected_phosphorus_difficulty_scales_the_hall_and_records_the_native_final_victory() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        phosphorus_fight_fixtures::DIFFICULTY_NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                phosphorus_fight_fixtures::DIFFICULTY_NAME,
                phosphorus_fight_fixtures::START,
                false,
            )
        },
    )
}
