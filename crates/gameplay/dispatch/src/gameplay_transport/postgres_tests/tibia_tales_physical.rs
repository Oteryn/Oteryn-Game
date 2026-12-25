use oteryn_gameplay_quests::quest::world_callbacks::Position;

use super::TestResult;

fn journey(name: &'static str, target: Position) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        super::quest_world_callbacks_fixtures::scenario(name, target, false)
    })
}

#[test]
fn tibia_tales_spider_cult_accept_destroy_spawn_and_report() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let target = super::tibia_tales_fixtures::physical_callbacks("spider-egg-")?
        .first()
        .and_then(|callback| callback.selector.position)
        .ok_or("first egg")?;
    journey("qengine-rewards-tibia-tales-spider-cult", target)
}

#[test]
fn tibia_tales_jack_places_five_distinct_kits_and_finishes() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let target = super::tibia_tales_fixtures::physical_callbacks("jack-statue")?
        .first()
        .and_then(|callback| callback.selector.position)
        .ok_or("Jack's statue")?;
    journey("qengine-rewards-tibia-tales-jack", target)
}
