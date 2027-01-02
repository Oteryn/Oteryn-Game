use super::reaudit_arena_lifecycle_fixtures::{Physical, physical_context};
use super::{TestResult, soulpit_shared_entry_fixtures};

fn scenario(wave: u32, mechanics: bool, case: Physical) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "vf10-drome",
        256 << 20,
        move || physical_context(wave, mechanics, false, case),
    )
}

#[test]
fn vf10_drome_failed_join_preserves_shared_wave() -> TestResult {
    scenario(0, false, Physical::FailedJoin)
}

#[test]
fn vf10_drome_accepted_entry_survives_busy_owners() -> TestResult {
    scenario(0, false, Physical::BusyInstall)
}

#[test]
fn vf10_drome_accepted_entry_is_finished_by_another_player() -> TestResult {
    scenario(0, false, Physical::LateInstall(false))
}

#[test]
fn vf10_drome_late_entry_joins_the_battle_where_it_is() -> TestResult {
    scenario(0, false, Physical::LateInstall(true))
}

#[test]
fn vf10_drome_status_finishes_rotated_battle() -> TestResult {
    scenario(20, true, Physical::RotationDuringBattle(false))
}

#[test]
fn vf10_drome_background_finishes_rotated_battle() -> TestResult {
    scenario(20, true, Physical::RotationDuringBattle(true))
}

#[test]
fn vf10_drome_initial_wave_limit() -> TestResult {
    scenario(
        crate::durability::tibiadrome::MAX_WAVE,
        true,
        Physical::InitialWaveLimit,
    )
}
#[test]
fn vf10_soulpit_return_stacks_at_occupied_authored_exit() -> TestResult {
    soulpit_shared_entry_fixtures::native::exit_scenario(false)
}

#[test]
fn vf10_soulpit_refused_return_keeps_the_survivor() -> TestResult {
    soulpit_shared_entry_fixtures::native::exit_scenario(true)
}
