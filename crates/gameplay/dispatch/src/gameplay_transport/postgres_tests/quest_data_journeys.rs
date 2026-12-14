use super::{TestResult, quest_data_journey_fixtures};

#[test]
fn quest_data_journeys() -> TestResult {
    if super::fixture::configured_admin()?.is_none() {
        return Ok(());
    }

    let filter = std::env::var("OTERYN_QUEST_JOURNEY_FILTER").ok();
    let sample = quest_data_journey_fixtures::sample_size()?;
    std::thread::Builder::new()
        .name("quest-data-journeys".into())
        .stack_size(64 << 20)
        .spawn(move || {
            quest_data_journey_fixtures::run(filter.as_deref(), sample)
                .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    Ok(())
}

#[test]
fn compiled_native_quest_journeys_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let filter = std::env::var("OTERYN_NATIVE_QUEST_JOURNEY_FILTER").ok();
    let sample = quest_data_journey_fixtures::sample_size()?;
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "compiled-native-quest-journeys",
        super::kill_reward_e2e_fixtures::scenario_thread::LARGE_STACK_BYTES,
        move || super::quest_integrity_journey_fixtures::run(filter.as_deref(), sample),
    )
}

#[test]
fn compiled_quest_journey_coverage() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::quest_journey_coverage_fixtures::coverage(false)
}

#[test]
fn quest_journey_allowlist_entries_still_occur() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::quest_journey_coverage_fixtures::coverage(true)
}

#[test]
fn compiled_native_quest_journeys_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let filter = std::env::var("OTERYN_NATIVE_QUEST_JOURNEY_FILTER").ok();
    let all = std::env::var("OTERYN_QUEST_JOURNEY_ALL").as_deref() == Ok("1");
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "compiled-native-quest-journeys",
        super::kill_reward_e2e_fixtures::scenario_thread::LARGE_STACK_BYTES,
        move || super::quest_integrity_journey_fixtures::run(filter.as_deref(), all),
    )
}

#[test]
fn compiled_quest_journey_coverage() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::quest_journey_coverage_fixtures::coverage(false)
}

#[test]
fn quest_journey_allowlist_entries_still_occur() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::quest_journey_coverage_fixtures::coverage(true)
}
