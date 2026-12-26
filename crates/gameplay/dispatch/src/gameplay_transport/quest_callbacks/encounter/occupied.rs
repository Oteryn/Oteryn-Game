//! What a player reads when the room behind a lever, a door or a step tile is taken.
use super::super::court_warlock::source_boss_lever;
use super::world_callbacks::{Callback, EncounterPhase, Trigger};

/// The words of `actions_bosses_levers.lua` for a room without one named boss.
const SOMEONE_INSIDE: &str = "It looks like there is someone inside.";

/// The row's own words come first. A boss lever names its boss as `boss_lever.lua` does, and a
/// step tile to one creature as the `actions_portal_minis_*.lua` scripts do. `None` for a room
/// that anybody may enter: its fight answers a use by itself.
pub(super) fn words(
    callback: &Callback,
    display_name: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let encounter = callback.effects.encounter.as_ref()?;
    if let Some(EncounterPhase::BossRoom(room)) = &encounter.phase {
        if room.open {
            return None;
        }
        if let Some(words) = &room.busy {
            return Some(words.clone());
        }
    }
    if let Some(words) = &encounter.busy {
        return Some(words.clone());
    }
    let named = if let Some(lever) = source_boss_lever(callback) {
        display_name(lever.creature())
            .map(|boss| format!("There's already someone fighting with {boss}."))
    } else if callback.trigger == Trigger::StepIn
        && let [monster] = encounter.monsters.as_slice()
    {
        display_name(&monster.creature).map(|boss| format!("There's someone fighting with {boss}."))
    } else {
        None
    };
    Some(named.unwrap_or_else(|| SOMEONE_INSIDE.into()))
}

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
