use super::{TestResult, quest_data_journey_fixtures};

#[test]
fn quest_data_journeys() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    let filter = std::env::var("OTERYN_QUEST_JOURNEY_FILTER").ok();
    std::thread::Builder::new()
        .name("quest-data-journeys".into())
        .stack_size(64 << 20)
        .spawn(move || {
            quest_data_journey_fixtures::run(filter.as_deref()).map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    Ok(())
}
