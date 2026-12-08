use super::{TestResult, quest_world_callbacks_fixtures, recifar_fixtures};

#[test]
fn only_a_fresh_cult_initiate_corpse_disguises_the_player_and_opens_recifar() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        recifar_fixtures::NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                recifar_fixtures::NAME,
                recifar_fixtures::START,
                false,
            )
        },
    )
}
