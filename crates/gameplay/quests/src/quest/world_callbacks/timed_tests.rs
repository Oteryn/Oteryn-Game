use super::*;

fn source() -> Result<serde_json::Value, String> {
    let callback = load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("/paradox-ghoul-switch"))
        .ok_or("source timed switch")?;
    serde_json::to_value(callback).map_err(|error| error.to_string())
}
fn author(callback: serde_json::Value) -> Result<Vec<Callback>, String> {
    parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string())
}
#[test]
fn timed_spawn_does_not_relax_ordinary_party_entry() -> Result<(), String> {
    let mut callback = source()?;
    author(callback.clone())?;
    callback["effects"]["encounter"]
        .as_object_mut()
        .ok_or("encounter")?
        .remove("timing");
    assert!(
        author(callback.clone()).is_err(),
        "zero-party spawning requires an explicit timing owner"
    );
    callback["effects"]["encounter"]["players"] = serde_json::json!([{"from":{"x":32481,"y":31904,"floor":-5},"to":{"x":32478,"y":31901,"floor":-5}}]);
    let party = author(callback)?;
    assert!(
        party[0]
            .effects
            .encounter
            .as_ref()
            .ok_or("party")?
            .timing
            .is_none()
    );
    let encoded = serde_json::to_value(&party[0]).map_err(|error| error.to_string())?;
    assert!(
        encoded["effects"]["encounter"].get("timing").is_none(),
        "legacy party serialization omits the new descriptor"
    );
    Ok(())
}
#[test]
fn timed_authoring_refuses_unbounded_delays_and_mixed_party_authority() -> Result<(), String> {
    for case in 0..4 {
        let mut callback = source()?;
        match case {
            0 => {
                callback["effects"]["encounter"]["timing"]["reset_after_ms"] =
                    serde_json::json!(2000)
            }
            1 => {
                callback["effects"]["encounter"]["timing"]["spawn_after_ms"] =
                    serde_json::json!(60001)
            }
            2 => {
                callback["effects"]["encounter"]["room_min"] =
                    serde_json::json!({"x":0,"y":0,"floor":-5});
                callback["effects"]["encounter"]["room_max"] =
                    serde_json::json!({"x":65535,"y":65535,"floor":-5});
            }
            _ => {
                callback["effects"]["encounter"]["players"] = serde_json::json!([{"from":{"x":32481,"y":31904,"floor":-5},"to":{"x":32478,"y":31901,"floor":-5}}])
            }
        }
        assert!(
            author(callback).is_err(),
            "unqualified timed descriptor {case}"
        );
    }
    Ok(())
}

#[test]
fn mortal_combat_schedule_and_arena_death_are_qualified() -> Result<(), String> {
    use crate::quest::source_deaths;
    let catalogue = crate::quest::loader::load_embedded_quest_state("arena-test")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = super::load_for(catalogue.catalogue())?;
    let arena = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/new-frontier-mortal-combat")
        .ok_or("arena callback")?;
    let room = arena.effects.encounter.as_ref().ok_or("arena room")?;
    let sequence = room.sequence.as_ref().ok_or("arena sequence")?;
    let start = 1234;
    let mut previous = start;
    for (index, wave) in sequence.waves.iter().enumerate() {
        let due = sequence
            .wave_deadline(start, index)
            .ok_or("wave deadline")?;
        assert_eq!(due - previous, 90_000_000);
        assert_eq!(
            wave.monsters.len(),
            if index + 1 == sequence.waves.len() {
                1
            } else {
                2
            }
        );
        previous = due;
    }
    assert!(
        sequence
            .timeout(start)
            .is_some_and(|timeout| timeout > previous)
    );
    let rule = source_deaths::rule(&sequence.death_transition).ok_or("death transition")?;
    assert!(
        catalogue
            .catalogue()
            .transition(&sequence.death_transition)
            .is_some()
    );
    assert!(rule.encounter_only);
    assert!(!source_deaths::tracks_creature(&rule.creature));

    let journal = crate::quest::log::loader::load_embedded_quest_log(&catalogue)?;
    let mission = journal
        .content
        .active()
        .quests()
        .iter()
        .find(|entry| entry.key == arena.quest)
        .and_then(|entry| {
            entry
                .missions
                .iter()
                .find(|mission| mission.name.contains("Mortal Combat"))
        })
        .ok_or("Mortal Combat journal")?;
    assert!(
        rule.effects
            .iter()
            .any(|effect| effect.track == mission.track)
    );

    let mut invalid = serde_json::to_value(arena).map_err(|error| error.to_string())?;
    let schedule = &mut invalid["effects"]["encounter"]["sequence"];
    schedule["waves"][0]["after_ms"] = schedule["waves"][1]["after_ms"].clone();
    assert!(author(invalid).is_err());
    Ok(())
}
