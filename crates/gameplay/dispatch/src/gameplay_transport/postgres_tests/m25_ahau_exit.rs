//! Exact donor Ahau entry and committed native STEP return, using the shared owner.
use super::m25_ahau_exit_fixtures::{ExitInput, scenario_case};

use super::TestResult;

#[test]
fn m25_ahau_native_step_exit_returns_exact_current_instance_participant_postgres() -> TestResult {
    scenario_case(ExitInput::Step)
}
#[test]
fn m25_ahau_player_push_exit_returns_only_pushed_participant_postgres() -> TestResult {
    scenario_case(ExitInput::Push)
}
#[test]
fn m25_ahau_walk_exit_returns_exact_current_instance_participant_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_case(ExitInput::Walk)
}
