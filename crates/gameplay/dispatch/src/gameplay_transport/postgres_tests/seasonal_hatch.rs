use super::TestResult;
use super::quest_world_callbacks_fixtures::scenario;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

fn spring_case(outside: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let callback = super::quest_world_callbacks_fixtures::callback("spring_into_life/nest-1")?;
    let position: Position = callback
        .selector
        .position
        .ok_or("public spring nest position")?;
    let name = if outside {
        "spring_into_life/nest-1#outside"
    } else {
        "spring_into_life/nest-1"
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        scenario(name, position, false)
    })
}

#[test]
fn spring_native_use_hatches_and_settles_one_journal_reward() -> TestResult {
    spring_case(false)
}

#[test]
fn spring_native_use_outside_season_creates_no_participation() -> TestResult {
    spring_case(true)
}
