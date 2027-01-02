#[test]
fn great_dragon_hunt_rejects_the_native_middle_lair_dragon_lord() {
    let transition = "oteryn:quest-transition/native-kills/great-dragon-hunt/dragon_lord";
    assert!(!super::admits_position(
        transition,
        Some((33055, 32676, -7))
    ));
    assert!(!super::admits_position(
        transition,
        Some((33055, 32676, -8))
    ));
}

#[test]
fn personal_egress_requires_prior_admission_and_cannot_carry_value() -> Result<(), String> {
    let mut value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/world-change-journals.json"
    ))
    .map_err(|error| error.to_string())?;
    for programme in value["programs"].as_array_mut().ok_or("programmes")? {
        let selected = programme["key"] == "fury_gates";
        programme["runtime_enabled"] = selected.into();
        if selected {
            let key = "oteryn:quest-callback/worldchg-m31/fury_gates/egress";
            programme["world_callbacks"]
                .as_array_mut()
                .ok_or("callbacks")?
                .retain(|c| c["key"].as_str() != Some(key));
            let mut exit = programme["world_callbacks"][0].clone();
            exit["key"] = key.into();
            exit["minimum_level"] = serde_json::Value::Null;
            exit["teleport"] = programme["world_callbacks"][0]["selector"]["position"].clone();
            exit["selector"] = programme["world_callbacks"][1]["selector"].clone();
            exit["storage"] = serde_json::json!([{"track":programme["phase_track"],
                "minimum":1,"maximum":7,"set":1,"at_least":true}]);
            programme["egress_callbacks"] = serde_json::json!([key]);
            programme["world_callbacks"]
                .as_array_mut()
                .ok_or("callbacks")?
                .push(exit);
        }
    }
    let document = super::parse(Box::leak(value.to_string().into_boxed_str()))?;
    let programme = document
        .programs
        .iter()
        .find(|p| p.runtime_enabled)
        .ok_or("fury")?;
    assert!(super::premium_required(
        programme,
        "oteryn:quest-callback/worldchg-m31/fury_gates/entry"
    ));
    assert!(!super::premium_required(
        programme,
        "oteryn:quest-callback/worldchg-m31/fury_gates/egress"
    ));
    let original_policy = super::executable_policy(programme)?;
    let mut without_exit = value.clone();
    let p = without_exit["programs"]
        .as_array_mut()
        .ok_or("programmes")?
        .iter_mut()
        .find(|p| p["key"] == "fury_gates")
        .ok_or("fury")?;
    p["egress_callbacks"] = serde_json::json!([]);
    p["world_callbacks"]
        .as_array_mut()
        .ok_or("callbacks")?
        .pop();
    let baseline = super::parse(Box::leak(without_exit.to_string().into_boxed_str()))?;
    let p = baseline
        .programs
        .iter()
        .find(|p| p.runtime_enabled)
        .ok_or("fury")?;
    assert_ne!(original_policy, super::executable_policy(p)?);
    for minimum in [0, -1] {
        let mut invalid = value.clone();
        let programme = invalid["programs"]
            .as_array_mut()
            .ok_or("programmes")?
            .iter_mut()
            .find(|p| p["key"] == "fury_gates")
            .ok_or("fury")?;
        let exit = programme["world_callbacks"]
            .as_array_mut()
            .ok_or("callbacks")?
            .last_mut()
            .ok_or("exit")?;
        exit["storage"][0]["minimum"] = minimum.into();
        assert!(super::parse(Box::leak(invalid.to_string().into_boxed_str())).is_err());
    }
    for (field, replacement) in [
        ("minimum_level", serde_json::json!(60)),
        ("storage", serde_json::json!([])),
        ("teleport", serde_json::json!({"x":1,"y":1,"floor":-7})),
        (
            "offerings",
            serde_json::json!([{"item":"oteryn:item/gold_coin","count":1}]),
        ),
        ("experience", serde_json::json!(100)),
    ] {
        let mut invalid = value.clone();
        let programme = invalid["programs"]
            .as_array_mut()
            .ok_or("programmes")?
            .iter_mut()
            .find(|p| p["key"] == "fury_gates")
            .ok_or("fury")?;
        let exit = programme["world_callbacks"]
            .as_array_mut()
            .ok_or("callbacks")?
            .last_mut()
            .ok_or("exit")?;
        exit[field] = replacement;
        assert!(
            super::parse(Box::leak(invalid.to_string().into_boxed_str())).is_err(),
            "accepted {field}"
        );
    }
    Ok(())
}

#[test]
fn native_counter_achievement_programme_requires_a_bound_goal() -> Result<(), String> {
    let mut value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/world-change-journals.json"
    ))
    .map_err(|error| error.to_string())?;
    for programme in value["programs"].as_array_mut().ok_or("programmes")? {
        programme["runtime_enabled"] = (programme["key"] == "fire_from_the_earth").into();
    }
    let mut document = super::parse(Box::leak(value.to_string().into_boxed_str()))?;
    let programme = document
        .programs
        .iter_mut()
        .find(|p| p.runtime_enabled)
        .ok_or("programme")?;
    assert_eq!(
        programme.achievement.as_deref(),
        Some("oteryn:achievement/fire_from_the_earth")
    );
    assert_eq!(programme.completion.counter_target, Some(50));
    for counter in &programme.counters {
        assert_eq!(
            super::counter_achievement(programme, counter.transition),
            programme.achievement.as_deref()
        );
    }
    for callback in &programme.world_callbacks {
        assert_eq!(
            super::counter_achievement(programme, callback["key"].as_str().ok_or("callback key")?),
            None
        );
    }
    assert_eq!(
        super::counter_achievement(
            programme,
            "oteryn:quest-transition/native-kills/m31/foreign/dragon"
        ),
        None
    );
    assert_eq!(
        super::counter_completion_achievement(
            "oteryn:quest-transition/native-kills/m31/foreign/dragon"
        )?,
        None,
        "foreign counter keys cannot grant achievements"
    );
    programme.runtime_enabled = false;
    assert_eq!(
        super::counter_achievement(programme, programme.counters[0].transition),
        None,
        "disabled source programmes cannot grant achievements"
    );
    for invalid in 0..5 {
        let mut bad = value.clone();
        let programme = bad["programs"]
            .as_array_mut()
            .ok_or("programmes")?
            .iter_mut()
            .find(|p| p["runtime_enabled"] == true)
            .ok_or("programme")?;
        match invalid {
            0 => programme["completion"]["counter_target"] = 49.into(),
            1 => programme["completion"]["counter_track"] = "oteryn:quest-progress/foreign".into(),
            2 => programme["completion"]["counter_target"] = serde_json::Value::Null,
            3 => programme["achievement"] = "oteryn:item.tibia.i2576".into(),
            _ => {
                programme["completion"] =
                    serde_json::json!({"callbacks":[],"counter_track":null,"counter_target":null})
            }
        }
        assert!(
            super::parse(Box::leak(bad.to_string().into_boxed_str())).is_err(),
            "unbound achievement case {invalid}"
        );
    }
    Ok(())
}

#[test]
fn personal_room_entry_rejects_unfenced_shared_or_remote_staging() -> Result<(), String> {
    let value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/world-change-journals.json"
    ))
    .map_err(|error| error.to_string())?;
    let programme = value["programs"]
        .as_array()
        .ok_or("programmes")?
        .iter()
        .find(|p| p["key"] == "insectoid_invasion")
        .ok_or("invasion")?;
    let callback: super::super::world_callbacks::Callback =
        serde_json::from_value(programme["world_callbacks"][0].clone())
            .map_err(|error| error.to_string())?;
    assert_eq!(callback.personal_room_entry(), callback.selector.position);
    super::super::world_callbacks::validate_callbacks(std::slice::from_ref(&callback))?;
    for case in 0..5 {
        let mut bad = callback.clone();
        match case {
            0 => bad.requires_world_admission = false,
            1 => bad.storage.clear(),
            2 => bad.trigger = super::super::world_callbacks::Trigger::Use,
            3 => bad.selector.position.as_mut().ok_or("selector")?.x += 1,
            _ => {
                let encounter = bad.effects.encounter.as_mut().ok_or("encounter")?;
                encounter.players.push(encounter.players[0].clone());
            }
        }
        assert_eq!(bad.personal_room_entry(), None, "staging case {case}");
        assert!(super::super::world_callbacks::validate_callbacks(&[bad]).is_err());
    }
    Ok(())
}

#[test]
fn personal_counter_goal_programmes_lower_without_premature_completion() -> Result<(), String> {
    for selected in ["insectoid_invasion", "jungle_camp"] {
        let mut value: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/world-change-journals.json"
        ))
        .map_err(|error| error.to_string())?;
        for program in value["programs"].as_array_mut().ok_or("programmes")? {
            program["runtime_enabled"] = (program["key"] == selected).into();
        }
        let source = Box::leak(value.to_string().into_boxed_str());
        let document = super::parse(source)?;
        let programme = document
            .programs
            .iter()
            .find(|p| p.runtime_enabled)
            .ok_or("programme")?;
        assert!(programme.completion.callbacks.is_empty());
        assert!(programme.completion.counter_track.is_some());
        let (track, target) = super::journal_end(programme)?;
        assert_eq!(
            Some(track.as_str()),
            programme.completion.counter_track.as_deref()
        );
        assert_eq!(Some(target), programme.completion.counter_target);
        for counter in &programme.counters {
            assert_eq!(
                super::completion_matches(programme, counter.transition),
                counter.track == track
            );
        }
        assert!(!super::completion_matches(
            programme,
            "oteryn:quest-transition/native-kills/m31/foreign/scout"
        ));
        assert!(
            programme
                .world_callbacks
                .iter()
                .all(|callback| !super::completion_matches(
                    programme,
                    callback["key"].as_str().unwrap_or_default()
                ))
        );
        for invalid in [
            serde_json::json!({"callbacks": [], "counter_track": track, "counter_target": 0}),
            serde_json::json!({"callbacks": [], "counter_track": track, "counter_target": target + 1}),
            serde_json::json!({"callbacks": [], "counter_track": "oteryn:quest-progress/foreign", "counter_target": target}),
            serde_json::json!({"callbacks": [], "counter_track": track, "counter_target": null}),
            serde_json::json!({"callbacks": [], "counter_track": null, "counter_target": target}),
            serde_json::json!({"callbacks": [programme.world_callbacks[0]["key"]], "counter_track": track, "counter_target": target}),
        ] {
            let mut bad = value.clone();
            let selected = bad["programs"]
                .as_array_mut()
                .ok_or("programmes")?
                .iter_mut()
                .find(|p| p["runtime_enabled"] == true)
                .ok_or("programme")?;
            selected["completion"] = invalid;
            assert!(super::parse(Box::leak(bad.to_string().into_boxed_str())).is_err());
        }
    }
    Ok(())
}

#[test]
fn native_counter_completion_requires_the_actual_goal_change() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("m31-goal-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let key = "oteryn:quest-transition/native-kills/m31/grimvale/werewolf";
    let counter = super::super::native_kills::counter(key).ok_or("counter")?;
    let mut transition = catalogue.transition(key).ok_or("transition")?.clone();
    transition.completes = true;
    for after in 1..=counter.maximum {
        let change = super::super::QuestTrackChange {
            track: counter.track.into(),
            before: after - 1,
            after,
        };
        assert_eq!(
            catalogue.completes_after(&transition, &[change]),
            after == counter.maximum
        );
    }
    assert!(!catalogue.completes_after(&transition, &[]));
    assert!(!catalogue.completes_after(
        &transition,
        &[super::super::QuestTrackChange {
            track: counter.gate.into(),
            before: 0,
            after: counter.maximum,
        }]
    ));
    Ok(())
}

#[test]
fn personal_programmes_reject_other_programmes_event_namespaces() -> Result<(), String> {
    let mut rejected = Vec::new();
    for (programme, family, field, prefix, foreign) in [
        (
            "grimvale",
            "world_callbacks",
            "key",
            "oteryn:quest-callback/worldchg-m31/",
            "fury_gates",
        ),
        (
            "grimvale",
            "counters",
            "transition",
            "oteryn:quest-transition/native-kills/m31/",
            "fury_gates",
        ),
        (
            "lumberjack",
            "npc_callbacks",
            "key",
            "oteryn:quest-reward/worldchg-m31/",
            "kingsday",
        ),
    ] {
        let mut value: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/world-change-journals.json"
        ))
        .map_err(|error| error.to_string())?;
        let mut old_key = None;
        for program in value["programs"].as_array_mut().ok_or("programmes")? {
            let selected = program["key"] == programme;
            program["runtime_enabled"] = selected.into();
            if selected {
                old_key = program[family][0][field].as_str().map(str::to_owned);
            }
        }
        let source = value.to_string();
        super::parse(Box::leak(source.clone().into_boxed_str()))?;
        let old_key = old_key.ok_or("event")?;
        let tail = old_key
            .strip_prefix(&format!("{prefix}{programme}/"))
            .ok_or("programme prefix")?;
        // Rewrite its stage/completion references too: rejection must come
        // from ownership, not an accidentally dangling event reference.
        let source = source.replace(&old_key, &format!("{prefix}{foreign}/{tail}"));
        rejected.push(
            super::parse(Box::leak(source.into_boxed_str()))
                .err()
                .is_some_and(|error| error.contains("ownership")),
        );
    }
    assert_eq!(rejected, [true, true, true]);
    Ok(())
}

#[test]
fn seasonal_hatch_registers_native_use_reward_and_journal() -> Result<(), String> {
    let event = oteryn_gameplay_world_change::owner::timed_hatch::events()
        .iter()
        .find(|event| event.key == "spring_into_life")
        .ok_or("Spring event")?;
    let program = super::document()?
        .programs
        .iter()
        .find(|program| program.quest == event.quest)
        .ok_or("Spring journal")?;
    assert!(program.runtime_enabled);
    for (index, nest) in event.hatch.nests.iter().enumerate() {
        let callback = program
            .compiled_world_callbacks
            .iter()
            .find(|callback| callback.key == event.start_callback(index))
            .ok_or("nest callback")?;
        let (x, y, z) = nest.position;
        assert_eq!(
            callback.selector.position,
            Some(super::super::world_callbacks::Position { x, y, floor: -z })
        );
        assert_eq!(callback.selector.appearance, Some(event.hatch.appearance));
    }
    let callback = super::npc_callbacks()?
        .into_iter()
        .find(|callback| callback.key == event.reward_callback())
        .ok_or("hatch reward callback")?;
    assert_eq!(callback.npc, event.hatch.npc);
    assert!(callback.completes && callback.per_occurrence_mint);
    assert_eq!(
        callback.give.ok_or("surprise nest")?.item,
        event.hatch.reward_item
    );
    let lowered = super::super::loader::load_embedded_quest_state("spring-test")
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        lowered
            .catalogue()
            .transition(&event.reward_callback())
            .is_some_and(|reward| reward.completes)
    );
    let journal = super::super::log::loader::load_embedded_quest_log(&lowered)?;
    assert!(
        journal
            .content
            .active()
            .quests()
            .iter()
            .any(|quest| quest.key == event.quest && quest.shown_in_quest_log)
    );
    Ok(())
}

fn npc_programme_fixture() -> Result<serde_json::Value, String> {
    let mut value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/world-change-journals.json"
    ))
    .map_err(|error| error.to_string())?;
    for program in value["programs"].as_array_mut().ok_or("programmes")? {
        let selected = program["key"].as_str() == Some("lumberjack");
        program["runtime_enabled"] = selected.into();
        if selected {
            program["minimum_level"] = 17.into();
            program["requires_premium"] = true.into();
            for callback in program["world_callbacks"]
                .as_array_mut()
                .ok_or("world callbacks")?
            {
                callback["minimum_level"] = 17.into();
            }
        }
    }
    Ok(value)
}

#[test]
fn personal_npc_barter_binds_value_terms_without_advancing_the_phase() -> Result<(), String> {
    let mut value = npc_programme_fixture()?;
    let programme = value["programs"]
        .as_array_mut()
        .ok_or("programmes")?
        .iter_mut()
        .find(|p| p["runtime_enabled"] == true)
        .ok_or("programme")?;
    let mut barter = programme["npc_callbacks"][0].clone();
    let key = "oteryn:quest-reward/worldchg-m31/lumberjack/wood";
    barter["key"] = key.into();
    barter["keywords"] = serde_json::json!(["sell wood"]);
    barter["repeatable"] = true.into();
    barter["storage"][0] = serde_json::json!({"track":programme["phase_track"],
        "minimum":2,"maximum":4,"set":2,"preserve":true});
    barter["take"] = serde_json::json!([{"item":"oteryn:item.tibia.i5901","count":1}]);
    barter["give"] = serde_json::json!({"item":"oteryn:item.tibia.i3031","count":50,"contents":[]});
    programme["npc_callbacks"]
        .as_array_mut()
        .ok_or("callbacks")?
        .push(barter);
    programme["stage_bindings"]["s2"]
        .as_array_mut()
        .ok_or("stage")?
        .push(key.into());
    let document = super::parse(Box::leak(value.to_string().into_boxed_str()))?;
    let programme = document
        .programs
        .iter()
        .find(|p| p.runtime_enabled)
        .ok_or("programme")?;
    let callback = super::lower_npc_callbacks(programme)?
        .into_iter()
        .find(|c| c.key == key)
        .ok_or("barter")?;
    assert!(
        callback.is_paid_exchange(),
        "an explicitly repeatable, guarded sale needs command-scoped mint receipts"
    );
    for unsafe_shape in 0..5 {
        let mut edited = callback.clone();
        match unsafe_shape {
            0 => edited.repeatable = false,
            1 => edited.completes = true,
            2 => edited.storage[0].preserve = false,
            3 => edited.carried_item = Some("oteryn:item.tibia.i5901".into()),
            _ => edited
                .state_ops
                .push(super::super::reward_callbacks::StateOperation {
                    track: programme.phase_track.clone(),
                    from: super::super::reward_callbacks::StateCondition::Any,
                    effect: super::super::reward_callbacks::StateMutation::Add { value: 1 },
                }),
        }
        assert!(
            !edited.is_paid_exchange(),
            "unsafe repeatable sale shape {unsafe_shape}"
        );
    }
    let catalogue = |callback: &super::super::reward_callbacks::RewardCallback| {
        super::super::QuestStateCatalogue::new(
            "m31-barter",
            programme
                .tracks
                .iter()
                .map(|track| super::super::QuestTrack {
                    key: track.key.clone(),
                    quest: track.quest.clone(),
                    initial: track.initial,
                    min: track.min,
                    max: track.max,
                })
                .collect(),
            vec![super::super::reward_callbacks::primary_transition(
                callback,
            )?],
        )
        .map_err(|error| format!("{error:?}"))
    };
    let original = catalogue(&callback)?;
    for phase in [2, 3, 4] {
        let stored = std::collections::BTreeMap::from([(programme.phase_track.clone(), phase)]);
        for _ in 0..2 {
            let changes = original
                .evaluate(original.transition(key).ok_or("transition")?, &stored, 0)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(changes.len(), 1);
            assert_eq!((changes[0].before, changes[0].after), (phase, phase));
        }
    }
    for phase in [-1, 0, 1, 5, 7] {
        let stored = std::collections::BTreeMap::from([(programme.phase_track.clone(), phase)]);
        assert!(
            original
                .evaluate(original.transition(key).ok_or("transition")?, &stored, 0)
                .is_err()
        );
    }
    let mut generic = callback.clone();
    generic.key = "oteryn:quest-reward/m31-generic-guarded-sale".into();
    generic.minimum_level = None;
    assert!(generic.is_paid_exchange());
    assert!(super::super::reward_callbacks::gated_binding(&generic)?.is_some());
    let before = catalogue(&generic)?.definition_hash(&programme.quest);
    generic.give.as_mut().ok_or("generic payment")?.count = 51;
    assert_ne!(
        before,
        catalogue(&generic)?.definition_hash(&programme.quest)
    );
    let mut legacy = generic;
    legacy.key = "oteryn:quest-reward/m31-legacy-guard".into();
    legacy.repeatable = false;
    assert!(super::super::reward_callbacks::gated_binding(&legacy)?.is_none());
    let legacy_transition = super::super::reward_callbacks::primary_transition(&legacy)?;
    assert!(
        legacy_transition
            .effects
            .iter()
            .all(|effect| effect.effect == super::super::QuestEffectKind::Add(0))
    );
    for edit in 0..4 {
        let mut edited = callback.clone();
        match edit {
            0 => edited.give.as_mut().ok_or("payment")?.count = 51,
            1 => edited.take.first_mut().ok_or("wood")?.count = 2,
            2 => edited.minimum_level = Some(18),
            _ => edited.requires_premium = false,
        }
        assert_ne!(
            original.definition_hash(&programme.quest),
            catalogue(&edited)?.definition_hash(&programme.quest),
            "barter terms {edit} are absent from the quest pin"
        );
    }
    let mut presentation = callback.clone();
    presentation.reply.push("A presentation edit.".into());
    presentation
        .sources
        .push("https://example.invalid/reference".into());
    assert_eq!(
        original.definition_hash(&programme.quest),
        catalogue(&presentation)?.definition_hash(&programme.quest)
    );
    Ok(())
}

#[test]
fn native_npc_journals_inherit_recipe_gates_and_complete_with_the_achievement() -> Result<(), String>
{
    let value = npc_programme_fixture()?;
    let source: &'static str = Box::leak(value.to_string().into_boxed_str());
    let document = super::parse(source)?;
    let program = document
        .programs
        .iter()
        .find(|p| p.runtime_enabled)
        .ok_or("NPC programme")?;
    let callbacks: Vec<super::super::reward_callbacks::RewardCallback> = program
        .npc_callbacks
        .iter()
        .cloned()
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    assert_eq!(callbacks.len(), 2);
    assert!(
        callbacks
            .iter()
            .all(|callback| callback.requires_premium && callback.minimum_level == Some(17))
    );
    let completion = callbacks
        .iter()
        .find(|callback| callback.completes)
        .ok_or("completion")?;
    assert_eq!(
        completion.achievement.as_deref(),
        Some("oteryn:achievement/whistle_blower")
    );
    assert!(program.completion.callbacks.contains(&completion.key));
    Ok(())
}
#[test]
fn npc_journals_reject_foreign_storage_and_unbound_achievements() -> Result<(), String> {
    for case in 0..4 {
        let mut value = npc_programme_fixture()?;
        let program = value["programs"]
            .as_array_mut()
            .ok_or("programmes")?
            .iter_mut()
            .find(|program| program["runtime_enabled"] == true)
            .ok_or("NPC programme")?;
        match case {
            0 => {
                program["npc_callbacks"][0]["storage"][0]["track"] =
                    "oteryn:quest-progress/world-change-journal/grimvale/phase".into()
            }
            1 => {
                program["npc_callbacks"][1]["achievement"] =
                    "oteryn:achievement/loyal_subject".into()
            }
            2 => {
                program["npc_callbacks"][0]["achievement"] =
                    "oteryn:achievement/whistle_blower".into()
            }
            _ => program["npc_callbacks"][1]["completes"] = false.into(),
        }
        let source: &'static str = Box::leak(value.to_string().into_boxed_str());
        assert!(
            super::parse(source).is_err(),
            "unbound NPC policy case {case}"
        );
    }
    Ok(())
}

#[test]
fn npc_bindings_cover_ungated_achievement_and_completion_terms() -> Result<(), String> {
    let value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/world-change-journals.json"
    ))
    .map_err(|error| error.to_string())?;
    let program = value["programs"]
        .as_array()
        .ok_or("programmes")?
        .iter()
        .find(|program| program["key"] == "kingsday")
        .ok_or("Kingsday")?;
    let mut callback: super::super::reward_callbacks::RewardCallback =
        serde_json::from_value(program["npc_callbacks"][0].clone())
            .map_err(|error| error.to_string())?;
    assert!(callback.minimum_level.is_none());
    let before = super::super::reward_callbacks::gated_binding(&callback)?.ok_or("NPC binding")?;
    callback.reply.push("Display-only revision".into());
    assert_eq!(
        Some(before),
        super::super::reward_callbacks::gated_binding(&callback)?
    );
    callback.achievement = Some("oteryn:achievement/whistle_blower".into());
    assert_ne!(
        Some(before),
        super::super::reward_callbacks::gated_binding(&callback)?
    );
    callback = serde_json::from_value(program["npc_callbacks"][0].clone())
        .map_err(|error| error.to_string())?;
    callback.completes = false;
    assert_ne!(
        Some(before),
        super::super::reward_callbacks::gated_binding(&callback)?
    );
    Ok(())
}

#[test]
fn activation_policy_binds_death_area_and_goal_but_not_display_text() -> Result<(), String> {
    let mut document = super::parse(include_str!(
        "../../../../../content/quests/world-change-journals.json"
    ))?;
    let p = document
        .programs
        .iter_mut()
        .find(|p| p.runtime_enabled && !p.counters.is_empty())
        .ok_or("counter program")?;
    let before = super::executable_policy(p)?;
    p.journal.name.push_str(" revised display");
    assert_eq!(before, super::executable_policy(p)?);
    p.counters[0].area[1] += 1;
    assert_ne!(before, super::executable_policy(p)?);
    p.counters[0].area[1] -= 1;
    p.counters[0].maximum += 1;
    assert_ne!(before, super::executable_policy(p)?);
    Ok(())
}
#[test]
fn personal_counter_uses_its_registered_native_owner() -> Result<(), String> {
    let counter = super::super::native_kills::counter(
        "oteryn:quest-transition/native-kills/m31/grimvale/werewolf",
    )
    .ok_or("personal counter")?;
    super::super::admission_binding::validate(&counter.transition(), false)?;
    Ok(())
}
#[test]
fn personal_encounters_require_fenced_single_player_admission() -> Result<(), String> {
    let callback = super::callbacks()?
        .into_iter()
        .find(|c| c.key.ends_with("grimvale/island"))
        .ok_or("island encounter")?;
    assert!(callback.effects.encounter.is_some());
    let mut value = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
    value["requires_world_admission"] = false.into();
    assert!(
        super::super::world_callbacks::parse(
            &serde_json::json!({"schema":1,"callbacks":[value]}).to_string()
        )
        .is_err()
    );
    let mut bad = callback;
    let extra = bad.effects.encounter.as_ref().ok_or("encounter")?.players[0].clone();
    bad.effects
        .encounter
        .as_mut()
        .ok_or("encounter")?
        .players
        .push(extra);
    assert!(
        super::super::world_callbacks::parse(
            &serde_json::json!({"schema":1,"callbacks":[bad]}).to_string()
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn personal_counters_require_the_frozen_native_scene() {
    let key = "oteryn:quest-transition/native-kills/m31/grimvale/werewolf";
    assert!(super::admits_position(key, Some((33312, 31709, -7))));
    for at in [
        None,
        Some((10, 10, -7)),
        Some((33312, 31709, 7)),
        Some((33312, 31709, -16)),
    ] {
        assert!(!super::admits_position(key, at));
    }
    assert!(!super::admits_position(
        "oteryn:quest-transition/native-kills/m31/unknown",
        Some((33312, 31709, -7))
    ));
    assert!(super::admits_position(
        "oteryn:quest-transition/native-kills/dragon-slayer-dragon",
        None
    ));
}
#[test]
fn variant_fishing_journal_reads_the_native_catch_track() -> Result<(), String> {
    let site = &oteryn_gameplay_world_change::fishing::RIVER;
    let lowered = super::super::loader::load_embedded_quest_state("river-test")
        .map_err(|error| format!("{error:?}"))?;
    let track = lowered.catalogue().track(site.track).ok_or("catch track")?;
    let journal = super::super::log::loader::load_embedded_quest_log(&lowered)?;
    let quest = journal
        .content
        .active()
        .quests()
        .iter()
        .find(|quest| quest.key == site.quest)
        .ok_or("river journal")?;
    let [mission] = quest.missions.as_slice() else {
        return Err("river mission".into());
    };
    assert_eq!(quest.start, Some((track.key.clone(), track.max)));
    assert_eq!((&mission.track, mission.end_value), (&track.key, track.max));
    assert!(lowered.catalogue().transition(site.transition).is_none());
    Ok(())
}

#[test]
fn m31_selected_native_journals_are_lowered_without_calendar_gates() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("m31-test")
        .map_err(|e| format!("{e:?}"))?;
    for key in ["fury_gates", "grimvale", "hive_outpost", "spirit_grounds"] {
        let phase = format!("oteryn:quest-progress/world-change-journal/{key}/phase");
        assert!(
            lowered.catalogue().tracks.contains_key(&phase),
            "missing personal {key} journal"
        );
    }
    let journal = super::super::log::loader::load_embedded_quest_log(&lowered)?;
    for key in [
        "oteryn:quest.fury_gates_mini_world_change",
        "oteryn:quest.grimvale_mini_world_change",
        "oteryn:quest.authored.hive_outpost_mini_world_change",
        "oteryn:quest.authored.spirit_grounds_mini_world_change",
    ] {
        assert!(
            journal
                .content
                .active()
                .quests()
                .iter()
                .any(|q| q.key == key && q.shown_in_quest_log && !q.missions.is_empty())
        );
    }
    Ok(())
}

use super::*;

#[test]
fn hive_journal_checks_western_defenders_before_tower_completion() -> Result<(), String> {
    use crate::quest::{loader, native_kills, world_callbacks};
    use std::collections::BTreeMap;

    let loaded =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let prefix = "oteryn:quest-callback/worldchg-m31/hive_born/";
    let callbacks = world_callbacks::load()?;
    for (checkpoint, phase) in [("eastern-inner", 4), ("western-inner", 7)] {
        let key = format!("{prefix}{checkpoint}");
        let callback = callbacks
            .iter()
            .find(|c| c.key == key)
            .ok_or("Hive checkpoint")?;
        let transition = catalogue.transition(&key).ok_or("Hive transition")?;
        assert!(selected_personal_world_transition(transition, callback));
        assert!(callback.requires_world_admission);
        assert_eq!(callback.storage[0].set, phase);
    }
    let east = catalogue
        .transition(&format!("{prefix}eastern-inner"))
        .ok_or("eastern checkpoint")?;
    let west = catalogue
        .transition(&format!("{prefix}western-inner"))
        .ok_or("western checkpoint")?;
    let counter = "oteryn:quest-transition/native-kills/m31/hive_born/crawler";
    let mut tracks = BTreeMap::new();
    assert!(
        !native_kills::active_for(catalogue, &tracks)
            .iter()
            .any(|key| key == counter)
    );
    let apply = |transition, tracks: &mut BTreeMap<String, i64>| {
        for change in catalogue
            .evaluate(transition, tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        Ok::<_, String>(())
    };
    apply(east, &mut tracks)?;
    let death = catalogue.transition(counter).ok_or("Crawler credit")?;
    assert!(selected_personal_counter_transition(death));
    assert!(admits_position(counter, Some((33490, 31197, -1))));
    assert!(!admits_position(counter, Some((33600, 31228, -1))));
    for _ in 0..10 {
        assert!(catalogue.evaluate(west, &tracks, 0).is_err());
        apply(death, &mut tracks)?;
    }
    assert!(west.completes);
    apply(west, &mut tracks)?;
    assert!(catalogue.evaluate(west, &tracks, 0).is_err());
    Ok(())
}

#[test]
fn worldchg_noodles_loads_collar_escort_and_terminal_journal() -> Result<(), String> {
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|err| format!("{err:?}"))?;
    let program = document()?
        .programs
        .iter()
        .find(|p| p.key == "noodles_is_gone")
        .ok_or("Noodles programme")?;
    let callbacks = crate::quest::reward_callbacks::load_for(lowered.catalogue())?;
    for callback in &program.npc_callbacks {
        let key = callback["key"].as_str().ok_or("callback key")?;
        let loaded = callbacks
            .iter()
            .find(|c| c.key == key)
            .ok_or("runtime callback")?;
        assert_eq!(loaded.quest, program.quest);
        let transition = lowered
            .catalogue()
            .transition(key)
            .ok_or("runtime transition")?;
        assert_eq!(transition.completes, loaded.completes);
        if key.ends_with("/escort") {
            assert_eq!(loaded.npc_tool_target(), Some("oteryn:npc.noodles"));
            assert!(loaded.take.is_empty());
        }
        if key.ends_with("/return") {
            assert!(loaded.completes);
            assert_eq!(loaded.achievement, program.achievement);
            assert_eq!(loaded.experience, Some(1000));
            assert_eq!(loaded.give.as_ref().map(|gift| gift.count), Some(5));
        }
    }
    let log = crate::quest::log::loader::load_embedded_quest_log(&lowered)?;
    let entry = log
        .content
        .active()
        .quests()
        .iter()
        .find(|q| q.key == program.quest)
        .ok_or("active journal")?;
    assert_eq!(entry.start, Some((program.phase_track.clone(), 1)));
    assert_eq!(
        entry.missions.first().map(|mission| mission.end_value),
        Some(3)
    );
    Ok(())
}

#[test]
fn down_the_drain_native_journal_binds_entry_goal_and_unconditional_exit() -> Result<(), String> {
    let quest = "oteryn:quest.authored.down_the_drain_mini_world_change";
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let program = selected_personal_program(quest).ok_or("Down the Drain journal")?;
    let gate = program.key.as_str();
    let entry = program
        .compiled_world_callbacks
        .iter()
        .find(|callback| callback.key.ends_with("/entry"))
        .ok_or("entry callback")?;
    let exit = program
        .compiled_world_callbacks
        .iter()
        .find(|callback| callback.key.ends_with("/egress"))
        .ok_or("egress callback")?;
    assert_eq!(entry.world_change.as_deref(), Some(gate));
    assert_eq!(exit.world_change, None);
    assert_eq!(entry.teleport, exit.selector.position);
    assert_ne!(exit.teleport, entry.selector.position);
    let counter = program
        .counters
        .first()
        .ok_or("Water Elemental objective")?;
    let transition = catalogue
        .transition(counter.transition)
        .ok_or("compiled native objective")?;
    assert!(selected_personal_counter_transition(transition));
    assert_eq!(transition.world_change.as_deref(), Some(gate));
    assert!(transition.completes);
    assert_eq!(
        counter_completion_achievement(counter.transition)?,
        program.achievement.as_deref()
    );
    assert!(!admits_position(counter.transition, None));
    assert!(!admits_position(
        counter.transition,
        Some((counter.area[0], counter.area[2], -7))
    ));
    let journal = crate::quest::log::loader::load_embedded_quest_log(&lowered)?;
    assert!(
        journal
            .content
            .active()
            .quests()
            .iter()
            .any(|row| row.key == quest && row.shown_in_quest_log)
    );
    Ok(())
}

#[test]
fn poacher_caves_journal_requires_cohort_kills_and_the_game_checkpoint() -> Result<(), String> {
    use crate::quest::world_callbacks::{self, Trigger};
    let program = document()?
        .programs
        .iter()
        .find(|p| p.key == "poacher_caves")
        .ok_or("Poacher Caves")?;
    assert!(program.runtime_enabled);
    let [counter] = program.counters.as_slice() else {
        return Err("expected one Poacher Caves counter".into());
    };
    let [survey, checkpoint] = program.compiled_world_callbacks.as_slice() else {
        return Err("expected survey and Game checkpoint".into());
    };
    assert_eq!(
        required_spawn_cohort(counter.transition),
        Some("poacher_caves")
    );
    assert_eq!(survey.trigger, Trigger::StepIn);
    assert_eq!(checkpoint.trigger, Trigger::StepIn);
    assert!(!completes(counter.transition));
    assert!(!completes(&survey.key));
    assert!(completes(&checkpoint.key));
    assert_eq!(
        world_callbacks::world_change_requirement(&checkpoint.key),
        Some(("poacher_caves", Some(2)))
    );
    assert!(
        checkpoint
            .storage
            .iter()
            .any(|guard| guard.track == counter.track
                && guard.minimum == counter.maximum
                && guard.maximum == counter.maximum)
    );
    let lowered = crate::quest::loader::load_embedded_quest_state("poacher-caves-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let start = catalogue
        .transition(&survey.key)
        .ok_or("survey transition")?;
    let kill = catalogue
        .transition(counter.transition)
        .ok_or("kill transition")?;
    let finish = catalogue
        .transition(&checkpoint.key)
        .ok_or("checkpoint transition")?;
    assert!(selected_personal_world_transition(start, survey));
    assert!(selected_personal_counter_transition(kill));
    assert!(selected_personal_world_transition(finish, checkpoint));
    assert!(checkpoint.teleport.is_some());
    assert!(finish.completes);
    let mut tracks = std::collections::BTreeMap::new();
    assert!(catalogue.evaluate(kill, &tracks, 0).is_err());
    let apply = |transition, tracks: &mut std::collections::BTreeMap<String, i64>| {
        for change in catalogue
            .evaluate(transition, tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        Ok::<_, String>(())
    };
    apply(start, &mut tracks)?;
    for _ in 0..counter.maximum {
        assert!(catalogue.evaluate(finish, &tracks, 0).is_err());
        apply(kill, &mut tracks)?;
    }
    apply(finish, &mut tracks)?;
    assert!(catalogue.evaluate(finish, &tracks, 0).is_err());
    let journal = crate::quest::log::loader::load_embedded_quest_log(&lowered)?;
    assert!(
        journal
            .content
            .active()
            .quests()
            .iter()
            .any(|quest| quest.key == program.quest && quest.shown_in_quest_log)
    );
    Ok(())
}

#[test]
fn only_the_authored_greeting_ends_the_kingsday_journey() -> Result<(), String> {
    let key = "oteryn:quest-reward/worldchg-m31/kingsday/greeting";
    let rows: Vec<_> = super::npc_callbacks()?
        .into_iter()
        .filter(super::kingsday_greeting)
        .collect();
    assert_eq!(
        rows.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(),
        [key]
    );
    let greeting = &rows[0];
    let changed: [fn(&mut crate::quest::reward_callbacks::RewardCallback); 4] = [
        |row| row.npc = "oteryn:npc.someone_else".into(),
        |row| row.key.push_str("/other"),
        |row| row.quest = super::LUMBERJACK_QUEST.into(),
        |row| row.storage[0].minimum = 0,
    ];
    for change in changed {
        let mut row = greeting.clone();
        change(&mut row);
        assert!(!super::kingsday_greeting(&row), "{}", row.key);
    }
    Ok(())
}
