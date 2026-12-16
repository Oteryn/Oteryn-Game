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

#[test]
fn recifar_gong_replays_five_lights_and_requires_their_order_at_the_eastern_gate() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "recifar-gong",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                recifar_fixtures::NAME,
                recifar_fixtures::GONG_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(&name, recifar_fixtures::GONG_APPROACH, false)
        },
    )
}

#[test]
fn the_foreman_clearance_opens_marrow_and_his_explanation_opens_maior_domus() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "make-believe-doctor-marrow",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                recifar_fixtures::NAME,
                recifar_fixtures::MARROW_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                recifar_fixtures::MARROW_APPROACH,
                false,
            )
        },
    )
}
