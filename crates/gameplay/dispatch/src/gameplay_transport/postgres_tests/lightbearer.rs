//! Real reset writer, world-event query, restart replay, and an expired basin.
use super::*;

#[test]
fn lightbearer_postgres_world_reset_query_restart_and_failure() -> TestResult {
    run("The Lightbearer")
}

#[test]
fn lightbearer_postgres_success_window_survives_restart_and_closes() -> TestResult {
    run("Fafnar")
}

fn run(announcement: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            world_event_fixtures::scenario_run(2, Some(announcement), false, None)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Lightbearer world query thread panicked")??;
    Ok(())
}
