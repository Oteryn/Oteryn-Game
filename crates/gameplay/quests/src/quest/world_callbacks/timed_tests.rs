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

#[test]
fn timed_solo_room_requires_bound_step_cooldown_and_external_exit() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let quest = "oteryn:quest.grimvale_quest";
    let previous = crate::quest::published_quest_pins::GRIMVALE_PRE_ANCIENT_FEUD;
    assert_eq!(
        crate::quest::npc_rules::legacy_defaults(catalogue, quest, &previous),
        Some(&Default::default()),
    );
    let rooms: Vec<_> = load()?
        .into_iter()
        .filter(|c| c.key.contains("grimvale-ancient-feud-enter-"))
        .collect();
    assert_eq!(rooms.len(), 4);
    let mut clocks = BTreeSet::new();
    for room in rooms {
        let transition = primary_transition(&room)?;
        crate::quest::admission_binding::validate(&transition, true)?;
        assert!(crate::quest::admission_binding::validate(&transition, false).is_err());
        assert!(transition.effects.iter().any(|effect| matches!(
            effect.effect,
            crate::quest::QuestEffectKind::SetNowWithBinding { .. }
        )));
        let clock = room.operations().next().ok_or("missing cooldown")?;
        assert!(clocks.insert(clock.track.clone()));
        let crate::quest::reward_callbacks::StateCondition::ElapsedAtLeast { seconds } = clock.from
        else {
            return Err("missing elapsed cooldown predicate".into());
        };
        let now = 1_000_000;
        let initial = std::collections::BTreeMap::new();
        assert_eq!(
            catalogue
                .evaluate(&transition, &initial, now)
                .map_err(|e| format!("{e:?}"))?[0]
                .after,
            now,
        );
        let stored = std::collections::BTreeMap::from([(clock.track.clone(), now)]);
        assert_eq!(
            catalogue.evaluate(&transition, &stored, now + i64::from(seconds) - 1),
            Err(crate::quest::QuestRefusal::StageMismatch),
        );
        assert!(
            catalogue
                .evaluate(&transition, &stored, now + i64::from(seconds))
                .is_ok()
        );

        let callback = serde_json::to_value(&room).map_err(|e| e.to_string())?;
        author(callback.clone())?;
        for field in ["trigger", "state_operations", "selector", "exit"] {
            let mut invalid = callback.clone();
            match field {
                "trigger" => invalid["trigger"] = serde_json::json!("use"),
                "state_operations" => invalid["state_operations"] = serde_json::json!([]),
                "selector" => invalid["selector"]["position"]["x"] = serde_json::json!(1),
                _ => {
                    invalid["effects"]["encounter"]["timing"]["eject_to"] =
                        invalid["effects"]["encounter"]["players"][0]["to"].clone();
                }
            }
            assert!(author(invalid).is_err(), "{field}");
        }
    }
    Ok(())
}
