//! Smaralda's Torch mark through boarding, clearing the lower deck and returning.

use super::TestResult;
use super::pirate_torch_journey_fixtures::{NAME, START};

#[test]
fn pirate_torch_voyage_gates_boarding_clears_the_deck_and_awards_one_crew_bag() -> TestResult {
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
        .map_err(|_| "Torch voyage dispatch thread failed")?
        .map_err(Into::into)
}
