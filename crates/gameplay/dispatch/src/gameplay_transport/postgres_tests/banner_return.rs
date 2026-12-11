use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn banner_return_opening_journal_qualification() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    for case in [
        "token-exchanges#banner-return-day",
        "token-exchanges#banner-return-night",
    ] {
        super::kill_reward_e2e_fixtures::scenario_thread::run(case, || {
            super::quest_world_callbacks_fixtures::scenario(
                case,
                Position {
                    x: 33294,
                    y: 31677,
                    floor: -15,
                },
                false,
            )
        })?;
    }
    Ok(())
}
