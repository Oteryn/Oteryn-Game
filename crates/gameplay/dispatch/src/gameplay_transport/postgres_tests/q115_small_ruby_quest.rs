//! The native fire-field placement earns source credit through the item move owner.
use super::{TestResult, l6_world_pickups_fixtures::RUBY};

#[test]
fn small_ruby_pickup_credit_is_exact_and_replenishes_on_reset() -> TestResult {
    run_case("l6-small-ruby-credit-reset")
}

#[test]
fn small_ruby_pickup_credit_follows_a_different_move_command() -> TestResult {
    run_case("l6-small-ruby-credit-recovery")
}

fn run_case(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            super::quest_world_callbacks_fixtures::scenario(name, RUBY, false)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Small Ruby pickup credit scenario panicked")??;
    Ok(())
}
