use super::*;

#[test]
fn scripted_teleport_is_explicit_native_player_content_and_legacy_defaults_are_identical()
-> Result<(), String> {
    let document: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/m03-25-years-time-machine.json"
    ))
    .map_err(|e| e.to_string())?;
    let mut value = document["quests"][0]["stages"][0]["trigger"]["callback"].clone();
    value["effects"] = serde_json::json!({"scripted_teleport":true});
    let parse_one = |value| parse(&serde_json::json!({"schema":1,"callbacks":[value]}).to_string());
    parse_one(value.clone())?;
    value["teleport"] = serde_json::Value::Null;
    assert!(
        parse_one(value.clone()).is_err(),
        "scripted landing requires a destination"
    );
    value = document["quests"][0]["stages"][0]["trigger"]["callback"].clone();
    value["effects"] = serde_json::json!({"scripted_teleport":true});
    value["selector"]["native"] = serde_json::Value::Null;
    assert!(
        parse_one(value.clone()).is_err(),
        "no unbound scripted placement"
    );
    value = document["quests"][0]["stages"][0]["trigger"]["callback"].clone();
    value["effects"] = serde_json::json!({"scripted_teleport":false});
    let explicit = parse_one(value.clone())?;
    value
        .as_object_mut()
        .ok_or("callback object")?
        .remove("effects");
    let legacy = parse_one(value)?;
    assert_eq!(
        explicit, legacy,
        "omitting the opt-in retains legacy callback hashes"
    );
    Ok(())
}

#[test]
fn every_machine_counterpart_keeps_one_catalogue_scoped_admission_owner() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let mut checked = 0;
    for callback in load_for(catalogue)?.iter().filter(|callback| {
        callback.quest == "oteryn:quest.25_years_of_tibia_quest"
            && callback
                .selector
                .appearance
                .is_some_and(|appearance| (25091..=25099).contains(&appearance))
    }) {
        let transition = catalogue
            .transition(&callback.key)
            .ok_or("machine transition")?;
        crate::quest::admission_binding::validate_for_catalogue(catalogue, transition, true)?;
        assert!(
            crate::quest::admission_binding::validate_for_catalogue(catalogue, transition, false)
                .is_err()
        );
        checked += 1;
    }
    assert_eq!(checked, 18);
    Ok(())
}

#[test]
fn temporal_tides_return_accepts_pre_statue_save_and_keeps_progress() -> Result<(), String> {
    use crate::quest::{QuestTrackChange, npc_rules, published_quest_pins::hash};

    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let key = "oteryn:quest-callback/m03/25-years/time-machine-return";
    let callback = resolved_callbacks(catalogue)?
        .iter()
        .find(|callback| callback.key == key)
        .ok_or("missing Temporal Tides return")?;
    assert!(callback.requires_durable_commit() && !callback.is_read_only());

    let saved = hash(b"b3c9c00ad772fce24335d2ce5574b2bb7c80721921c575c49657370acf499800");
    assert_ne!(catalogue.definition_hash(&callback.quest), Some(saved));
    let defaults = npc_rules::legacy_defaults(catalogue, &callback.quest, &saved)
        .ok_or("pre-statue save refused by the world callback writer's pin check")?;
    assert!(defaults.is_empty());

    let track = "oteryn:quest-progress/chosen-source/25_years_of_tibia_quest/s1";
    let transition = catalogue
        .transition(key)
        .ok_or("missing return transition")?;
    let changes = catalogue
        .evaluate(transition, &[(track.into(), 1)].into(), 0)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        changes,
        [QuestTrackChange {
            track: track.into(),
            before: 1,
            after: 1,
        }]
    );
    Ok(())
}

#[test]
fn temporal_tides_lion_statues_keep_the_flower_and_preserve_progress() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = resolved_callbacks(catalogue)?;
    for (source, destination) in [(33516, 33521), (33521, 33516)] {
        let key = format!("oteryn:quest-callback/m03/25-years/lion-statue-{source}");
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or_else(|| format!("missing Temporal Tides lion statue {source}"))?;
        assert_eq!(
            callback.selector.native,
            Some(NativeSelector {
                position: Position {
                    x: source,
                    y: 31043,
                    floor: -8,
                },
                ordinal: 2,
                appearance: 34015,
            })
        );
        assert_eq!(
            callback.teleport,
            Some(Position {
                x: destination,
                y: 31044,
                floor: -8,
            })
        );
        assert!(callback.effects.scripted_teleport);
        assert_eq!(
            callback.present,
            [super::super::reward_callbacks::ItemAmount {
                item: "oteryn:item.tibia.i34008".into(),
                count: 1,
                fluid_subtype: None,
            }]
        );
        assert!(callback.offerings.is_empty());
        assert!(!callback.has_state_writes());
        let transition = catalogue.transition(&key).ok_or("lion statue transition")?;
        crate::quest::admission_binding::validate_for_catalogue(catalogue, transition, true)?;
    }
    Ok(())
}

#[test]
fn winter_bloom_door_admits_a_bounded_ten_minute_hunt() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = resolved_callbacks(catalogue)?;
    let entry = callbacks
        .iter()
        .find(|callback| {
            callback.key == "oteryn:quest-callback/authored-within-the-tides/winter-entry"
        })
        .ok_or("Winter Bloom door")?;
    assert_eq!(entry.trigger, Trigger::Use);
    assert!(entry.requires_world_admission);
    let room = entry
        .effects
        .encounter
        .as_ref()
        .ok_or("Winter Bloom room")?;
    assert_eq!(room.return_after_ms, Some(600_000));
    assert_eq!(
        room.return_position,
        Some(Position {
            x: 32926,
            y: 32660,
            floor: -8
        })
    );
    let [member] = room.monsters.as_slice() else {
        return Err("Winter Bloom room must have exactly one boss".into());
    };
    assert_eq!(member.creature, "oteryn:creature.the_winter_bloom");
    let before_hunt = crate::quest::published_quest_pins::hash(
        b"1cc07b2d2fcb9c3f1a67a58adab38f4a0f204867393fae99856272e286a7ed09",
    );
    assert_ne!(catalogue.definition_hash(&entry.quest), Some(before_hunt));
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue, &entry.quest, &before_hunt).is_some()
    );
    Ok(())
}
