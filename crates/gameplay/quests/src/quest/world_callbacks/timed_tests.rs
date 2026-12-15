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
fn rookie_fortress_recovery_requires_fenced_solo_entry_and_external_return() -> Result<(), String> {
    let mut callback = rookie_rows()?
        .into_iter()
        .find(|row| {
            row["key"]
                .as_str()
                .is_some_and(|key| key.ends_with("/rookie-fortress-admission"))
        })
        .ok_or("missing authored solo encounter")?;
    let room_position = callback["effects"]["encounter"]["players"][0]["to"].clone();
    author(callback.clone())?;
    for (field, invalid) in [
        ("timeout_ms", serde_json::json!(0)),
        ("return_to", room_position),
    ] {
        let mut bad = callback.clone();
        bad["effects"]["encounter_recovery"][field] = invalid;
        assert!(author(bad).is_err());
    }
    callback["requires_world_admission"] = serde_json::json!(false);
    assert!(author(callback).is_err());
    Ok(())
}

#[test]
fn rookie_fortress_recovery_loads_the_native_quest_catalogue() -> Result<(), String> {
    let mut world = Vec::new();
    let mut errors = Vec::new();
    for row in rookie_rows()? {
        match author(row) {
            Ok(rows) => world.extend(rows),
            Err(error) => errors.push(error),
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    let entry = world
        .iter()
        .find(|row| row.key.ends_with("/rookie-fortress-admission"))
        .ok_or("missing native entry")?;
    let exit = world
        .iter()
        .find(|row| row.key.ends_with("/rookie-treasure-entry"))
        .ok_or("missing native treasure entry")?;
    assert_eq!(
        exit.effects.encounter_victory.as_deref(),
        Some(entry.key.as_str())
    );
    let lowered = crate::quest::loader::load_embedded_quest_state("rookie-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    assert!(catalogue.transition(&entry.key).is_some());
    assert!(catalogue.transition(&exit.key).is_some());
    let finish = catalogue
        .transition("oteryn:quest-reward/rookie-victory")
        .ok_or("missing Vascalir turn-in")?;
    assert!(finish.completes);

    let mut tracks = BTreeMap::new();
    assert_eq!(
        catalogue.evaluate(finish, &tracks, 1),
        Err(crate::quest::QuestRefusal::StageMismatch)
    );
    let history = [
        ("reward", "rookie-start", 1),
        ("callback", "rookie-stone-pile-1", 1),
        ("callback", "rookie-catapult-1", 1),
        ("callback", "rookie-stone-pile-1", 1),
        ("callback", "rookie-catapult-2", 1),
        ("reward", "rookie-defence", 1),
        ("reward", "rookie-rats", 1),
        ("transition", "rookie-guard/rational-request-rat-death", 5),
        ("reward", "rookie-rats-done", 1),
        ("reward", "rookie-herbs", 1),
        ("reward", "rookie-herbs-delivered", 1),
        ("reward", "rookie-potions", 1),
        ("reward", "rookie-ring", 1),
        ("reward", "rookie-home-brewed", 1),
        ("reward", "rookie-spider", 1),
        ("callback", "rookie-grease", 1),
        ("callback", "rookie-web", 1),
        ("reward", "rookie-spider-done", 1),
        ("reward", "rookie-wolf", 1),
        ("callback", "rookie-skinning-knife", 1),
        ("callback", "rookie-wolf-hide", 1),
        ("callback", "rookie-den-exit", 1),
        ("reward", "rookie-wolf-done", 1),
        ("reward", "rookie-library-search", 1),
        ("callback", "rookie-library", 1),
        ("reward", "rookie-library-done", 1),
        ("reward", "rookie-bank", 1),
        ("reward", "rookie-bank-done", 1),
        ("reward", "rookie-trolls", 1),
        ("callback", "rookie-tunnel", 1),
        ("callback", "rookie-pick", 1),
        ("callback", "rookie-pillar-1", 1),
        ("callback", "rookie-pillar-2", 1),
        ("callback", "rookie-pillar-3", 1),
        ("callback", "rookie-pillar-4", 1),
        ("callback", "rookie-pillar-5", 1),
        ("callback", "rookie-tunnel-exit", 1),
        ("reward", "rookie-trolls-report", 1),
        ("reward", "rookie-trolls-done", 1),
        ("reward", "rookie-tomb", 1),
        ("callback", "rookie-sarcophagus", 1),
        ("reward", "rookie-tomb-report", 1),
        ("reward", "rookie-tomb-done", 1),
        ("reward", "m09-rookie-mission11", 1),
        ("callback", "rookie-wasp-tower", 1),
        ("reward", "rookie-wasp-flask-use", 1),
        ("reward", "rookie-wasp-poison", 1),
        ("reward", "rookie-wasp-reward", 1),
        ("reward", "rookie-fortress-start", 1),
        ("callback", "rookie-academy-supplies", 1),
        ("callback", "rookie-knock-out-guard", 1),
        ("callback", "rookie-orc-disguise", 1),
        ("callback", "rookie-fortress-gate", 1),
        ("callback", "rookie-distract-guard", 1),
        ("callback", "rookie-fortress-interior", 1),
        ("callback", "rookie-poison-soup", 1),
        ("reward", "rookie-berserker-trap", 1),
        ("callback", "rookie-lair", 1),
        ("callback", "rookie-barrier-lever-6", 1),
        ("callback", "rookie-fortress-admission", 2),
        ("callback", "rookie-treasure-entry", 1),
        ("callback", "rookie-ruby", 1),
        ("callback", "rookie-platinum", 1),
        ("callback", "rookie-treasure-exit", 1),
        ("reward", "rookie-victory", 1),
    ];
    let mut now = 120;
    for (kind, stage, occurrences) in history {
        let key = format!("oteryn:quest-{kind}/{stage}");
        let transition = catalogue.transition(&key).ok_or_else(|| key.clone())?;
        for _ in 0..occurrences {
            let changes = catalogue
                .evaluate(transition, &tracks, now)
                .map_err(|error| format!("{key}: {error:?}"))?;
            tracks.extend(
                changes
                    .into_iter()
                    .map(|change| (change.track, change.after)),
            );
            now += 120;
        }
    }
    assert_eq!(
        catalogue.evaluate(finish, &tracks, 1),
        Err(crate::quest::QuestRefusal::StageMismatch)
    );
    Ok(())
}

fn rookie_rows() -> Result<Vec<serde_json::Value>, String> {
    let document: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/world-callbacks/q115-rookie-guard.json"
    ))
    .map_err(|error| error.to_string())?;
    document["callbacks"]
        .as_array()
        .cloned()
        .ok_or("Rookie Guard callbacks".into())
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
