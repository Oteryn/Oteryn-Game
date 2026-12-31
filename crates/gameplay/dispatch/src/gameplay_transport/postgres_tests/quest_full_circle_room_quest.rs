use super::{
    TestResult, kill_reward_e2e_fixtures::scenario_thread, m06_keys_fixtures,
    quest_catalogue_chests_fixtures, quest_container_chests_fixtures,
    quest_data_journey_fixtures as journey,
};
use oteryn_gameplay_quests::quest::authored_bindings::compiled_quest_documents;
use serde_json::Value;
use std::time::Instant;

#[test]
fn circle_room_full_journey() -> TestResult {
    if super::fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    let started = Instant::now();
    scenario_thread::run_with_stack("circle-room", 256 << 20, play)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED circle-room duration={:?}",
        started.elapsed()
    );
    Ok(())
}

fn play() -> TestResult {
    let catalogue = quest_container_chests_fixtures::embedded_catalogue()?;
    let cases = quest_catalogue_chests_fixtures::cases()?;
    for (_, document) in compiled_quest_documents() {
        let shard: Value = serde_json::from_str(document)?;
        for record in shard["records"].as_array().ok_or("quest records")? {
            let definition = &record["definition"];
            if definition["display_name"] != "Circle Room Quest" {
                continue;
            }
            let key = definition["identity"]["key"].as_str().ok_or("quest key")?;
            let (chests, level) = journey::plan(definition, key, &catalogue, &cases)?;
            assert_eq!(definition["requirements"]["premium"], false);
            // Crystal 201189f8 data-global/startup/tables/chest.lua:1525-1539.
            let [hammer, axe] = chests.as_slice() else {
                return Err("expected both Circle Room rewards".into());
            };
            assert_eq!(
                (hammer.unique, hammer.root.as_str(), hammer.quantity),
                (6122, "oteryn:item.tibia.i3279", 1)
            );
            assert_eq!(
                (axe.unique, axe.root.as_str(), axe.quantity),
                (6123, "oteryn:item.tibia.i3323", 1)
            );
            // Prepare the approach at the expertise door. USE must fail one
            // level below the threshold and move the player inside at level 32.
            expertise_door(level)?;

            // The door carries no quest state. Start a fresh free character
            // at the room approach at the same level, then walk both legs.
            // The driver checks inventory, both tracks, last-claim completion,
            // refused duplicate uses and the final refusal after reconnect.
            let plans = [(key.to_owned(), chests, false, level)];
            assert_eq!(journey::run_chests(&catalogue, &plans, 1, true)?, (1, 1));
            return Ok(());
        }
    }
    Err("missing Circle Room Quest definition".into())
}

fn expertise_door(level: u32) -> TestResult {
    let startup: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/world-bundle-compiler/data/crystal-startup-bindings.json"
    )))?;
    let mut doors = startup["bindings"]
        .as_array()
        .ok_or("startup bindings")?
        .iter()
        .filter(|row| row["category"] == "level" && row["value"] == 1032);
    let door = doors.next().ok_or("Circle Room level door")?;
    assert!(doors.next().is_none());
    let action: u16 = serde_json::from_value(door["value"].clone())?;
    assert_eq!(u32::from(action) - 1000, level);
    let (x, y, z): (u16, u16, i8) = serde_json::from_value(door["position"].clone())?;
    let appearance = serde_json::from_value(door["item"].clone())?;
    m06_keys_fixtures::scenario(Some((x, y, -z, appearance, action)))
}
