//! The published Thais contact through the native cellar and potion award.

use super::TestResult;
use super::annual_vintage_journey_fixtures::{NAME, START};

#[test]
fn annual_vintage_uses_hunted_berries_and_gruffy_awards_one_daily_batch() -> TestResult {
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
        .map_err(|_| "Annual Autumn Vintage dispatch thread failed")?
        .map_err(Into::into)
}
