//! Crystal startup/tables/item.lua 2294–2312. Production B3 lacks the source AIDs.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn putrefactory_plain_spheres_use_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    for (name, x, y, floor) in [
        ("rotten-putrefactory-enter", 34120, 31978, -14),
        ("rotten-putrefactory-leave", 34101, 31677, -13),
        ("rotten-putrefactory-full-counter", 34065, 31716, -15),
    ] {
        super::kill_reward_e2e_fixtures::scenario_thread::run("putrefactory-sphere", move || {
            super::quest_world_callbacks_fixtures::scenario(name, Position { x, y, floor }, false)
        })?;
    }
    Ok(())
}
