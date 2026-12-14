//! Ratha’s recovery, Fryclops’s launch and the Draccoon’s final reward.

use super::TestResult;
use super::cook_journey_fixtures::{BULLWRECK_VARIANT, NAME, START};

#[test]
fn bullwreck_credits_the_native_teleport_controller_once_after_entering_the_lair() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        BULLWRECK_VARIANT,
        256 << 20,
        || {
            super::quest_world_callbacks_fixtures::scenario(
                &format!("{NAME}#{BULLWRECK_VARIANT}"),
                START,
                false,
            )
        },
    )
}

#[test]
fn the_draccoon_recovers_ratha_and_awards_the_herald_outfit_after_fryclops() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            super::quest_world_callbacks_fixtures::scenario(NAME, START, false)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Cook journey dispatch thread failed")?
        .map_err(Into::into)
}
