//! Crystal creaturescripts_putrefactory-x.lua:155-220 and Fandom Putrefactory.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn putrefactory_reservoir_use_replay_and_cooldown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rotten-reservoir", || {
        super::quest_world_callbacks_fixtures::scenario(
            "rotten-putrefactory-charge-1-add",
            Position {
                x: 34081,
                y: 31704,
                floor: -14,
            },
            false,
        )
    })
}

#[test]
fn jaded_roots_reservoir_use_replay_and_cooldown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rotten-reservoir", || {
        super::quest_world_callbacks_fixtures::scenario(
            "rotten-jaded-roots-charge-1-add",
            Position {
                x: 33839,
                y: 31728,
                floor: -14,
            },
            false,
        )
    })
}

#[test]
fn darklight_obelisks_use_and_replay_in_both_areas() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    for (name, x, y) in [
        ("rotten-gloom-pillars-charge-1-add", 33828, 31843),
        ("rotten-darklight-core-charge-1-add", 34023, 31811),
    ] {
        super::kill_reward_e2e_fixtures::scenario_thread::run("rotten-obelisk", move || {
            super::quest_world_callbacks_fixtures::scenario(
                name,
                Position { x, y, floor: -14 },
                false,
            )
        })?;
    }
    Ok(())
}
