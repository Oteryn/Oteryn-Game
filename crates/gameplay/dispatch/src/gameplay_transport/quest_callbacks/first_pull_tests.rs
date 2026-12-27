//! The state of the character chooses between the two rows of one lever.
use super::{Callback, unique_eligible};
use std::collections::BTreeMap;

const TRACK: &str = "oteryn:quest-progress/test/programme";

fn rows() -> Result<[Callback; 2], String> {
    let file: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../quests/src/quest/world_callbacks/boss_room_fights.json"
    ))
    .map_err(|error| error.to_string())?;
    let fight = file["callbacks"].get(0).cloned().ok_or("no fight")?;
    let mut step = fight.clone();
    step["key"] = "oteryn:quest-callback/test/first-pull".into();
    step["effects"] = serde_json::json!({});
    step["storage"] = serde_json::json!([{"track": TRACK, "minimum": 0, "maximum": 0, "set": 1}]);
    let read = |row| serde_json::from_value(row).map_err(|error| error.to_string());
    Ok([read(step)?, read(fight)?])
}

#[test]
fn the_first_pull_is_the_quest_step_and_every_later_pull_the_fight() -> Result<(), String> {
    let [step, fight] = rows()?;
    for (stage, expected) in [(0, &step), (1, &fight), (5, &fight)] {
        let tracks = BTreeMap::from([(TRACK.to_owned(), stage)]);
        for order in [[&step, &fight], [&fight, &step]] {
            assert_eq!(
                unique_eligible(order, &tracks, None).map(|row| &row.key),
                Some(&expected.key),
                "stage {stage}"
            );
        }
    }
    Ok(())
}
