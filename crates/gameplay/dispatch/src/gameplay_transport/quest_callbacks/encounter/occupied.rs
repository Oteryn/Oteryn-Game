//! What a player reads when the room behind a lever, a door or a step tile is taken.
#[cfg(test)]
use super::world_callbacks::Callback;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::encounter::occupied::SOMEONE_INSIDE;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::encounter::occupied::words;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use serde_json::json;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn row(trigger: &str, monsters: usize, busy: Option<&str>) -> serde_json::Result<Callback> {
        let at = |x: u16| json!({"x": x, "y": 100, "floor": 0});
        let monsters: Vec<_> = (0..monsters)
            .map(|n| json!({"position": at(105 + n as u16), "creature": "oteryn:creature.rat"}))
            .collect();
        let mut encounter = json!({
            "minimum_level": 8, "players": [{"from": at(90), "to": at(101)}],
            "monsters": monsters, "room_min": at(100), "room_max": at(110),
        });
        if let Some(busy) = busy {
            encounter["busy"] = busy.into();
        }
        serde_json::from_value(json!({
            "key": "oteryn:quest-callback/test-room", "quest": "oteryn:quest.test_room",
            "trigger": trigger, "selector": {}, "lever": null, "reversible": false,
            "passages": [], "teleport": null, "effects": {"encounter": encounter},
            "storage": [], "offerings": [], "return_on_failure": false,
            "failure_message": null, "success_message": null, "sources": []
        }))
    }

    #[test]
    fn a_taken_room_answers_with_its_own_words_then_its_creature_then_the_general_text()
    -> TestResult {
        let name = |key: &str| (key == "oteryn:creature.rat").then(|| "Rat".to_owned());
        let answer = |callback: &Callback| words(callback, name);
        assert_eq!(
            answer(&row("use", 1, Some("The arena is already in use."))?).as_deref(),
            Some("The arena is already in use.")
        );
        assert_eq!(
            answer(&row("step_in", 1, None)?).as_deref(),
            Some("There's someone fighting with Rat.")
        );
        assert_eq!(
            answer(&row("step_in", 2, None)?).as_deref(),
            Some(SOMEONE_INSIDE)
        );
        assert_eq!(
            answer(&row("use", 1, None)?).as_deref(),
            Some(SOMEONE_INSIDE)
        );
        Ok(())
    }

    #[test]
    fn a_boss_lever_names_its_boss() -> TestResult {
        let mut lever = row("use", 1, None)?;
        lever.key = oteryn_gameplay_quests::quest::world_callbacks::cradle::KEY.into();
        assert_eq!(
            words(&lever, |key| (key == "oteryn:creature.the_monster")
                .then(|| "The Monster".to_owned()))
            .as_deref(),
            Some("There's already someone fighting with The Monster.")
        );
        Ok(())
    }
}
