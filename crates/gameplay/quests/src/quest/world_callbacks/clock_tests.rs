//! World ingress must carry the same native time operations as NPC ingress.
use super::*;

#[test]
fn world_callback_clock_operations_are_lowered_and_bounded() -> Result<(), String> {
    let mut value = serde_json::to_value(
        load()?
            .into_iter()
            .find(|c| !c.storage.is_empty() && !c.reversible && c.native_rule.is_none())
            .ok_or("world fixture")?,
    )
    .map_err(|e| e.to_string())?;
    value["state_ops"] = serde_json::json!([{
        "track":"oteryn:quest-progress/clock-test/last-use",
        "from":{"kind":"elapsed_at_least","seconds":3600},
        "effect":{"kind":"set_now"}
    }]);
    let callbacks = parse(&serde_json::json!({"schema":1,"callbacks":[value]}).to_string())?;
    let transition = primary_transition(&callbacks[0])?;
    assert!(transition.effects.iter().any(|effect| effect.track
        == "oteryn:quest-progress/clock-test/last-use"
        && effect.from == QuestComparison::ElapsedAtLeast(3600)
        && effect.effect == QuestEffectKind::SetNow));
    let callback = &callbacks[0];
    let empty =
        QuestStateCatalogue::new("clock-test", vec![], vec![]).map_err(|e| format!("{e:?}"))?;
    let catalogue = extend_callbacks(empty, &callbacks)?;
    let now = 1_700_000_000;
    let stored = std::collections::BTreeMap::from_iter(
        callback
            .storage
            .iter()
            .map(|s| (s.track.clone(), s.minimum))
            .chain([(
                "oteryn:quest-progress/clock-test/last-use".into(),
                now - 3599,
            )]),
    );
    assert_eq!(
        catalogue.evaluate(&transition, &stored, now),
        Err(crate::quest::QuestRefusal::StageMismatch)
    );
    let changes = catalogue
        .evaluate(&transition, &stored, now + 1)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(changes.last().ok_or("clock change")?.after, now + 1);
    let mut bad = serde_json::to_value(callback).map_err(|e| e.to_string())?;
    bad["state_ops"][0]["track"] = serde_json::Value::String(callback.storage[0].track.clone());
    assert!(parse(&serde_json::json!({"schema":1,"callbacks":[bad]}).to_string()).is_err());
    let mut clock_only = callback.clone();
    clock_only.storage.clear();
    clock_only.requires_world_admission = false;
    clock_only.minimum_level = None;
    clock_only.offerings.clear();
    clock_only.item_on_target = None;
    clock_only.monk_reward = None;
    clock_only.effects = Default::default();
    parse(&serde_json::json!({"schema":1,"callbacks":[clock_only]}).to_string())?;
    assert!(clock_only.has_personal_state());
    assert_eq!(primary_transition(&clock_only)?.effects.len(), 1);
    Ok(())
}

#[test]
fn elapsed_clock_can_own_a_repeatable_world_reward_epoch() -> Result<(), String> {
    let mut callback = load()?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-callback/l2-djinn-tear-fountain")
        .ok_or("world reward fixture")?;
    let reward = callback.effects.item_reward.clone();
    callback.storage.clear();
    callback.minimum_level = None;
    callback.requires_world_admission = false;
    callback.opening_only = false;
    callback.reversible = false;
    callback.native_rule = None;
    callback.monk_reward = None;
    callback.item_on_target = None;
    callback.offerings.clear();
    callback.world_requirements.clear();
    let track = "oteryn:quest-progress/clock-test/reward-epoch";
    callback.state_ops = serde_json::from_value(serde_json::json!([{
        "track":track,"from":{"kind":"elapsed_at_least","seconds":86400},
        "effect":{"kind":"set_now"}
    }]))
    .map_err(|e| e.to_string())?;
    callback.effects = serde_json::from_value(serde_json::json!({
        "item_reward":reward,"item_reward_cycle":track
    }))
    .map_err(|e| e.to_string())?;
    let document = |c: &Callback| serde_json::json!({"schema":1,"callbacks":[c]}).to_string();
    parse(&document(&callback))?;
    for from in [
        serde_json::json!({"kind":"any"}),
        serde_json::json!({"kind":"elapsed_at_least","seconds":0}),
    ] {
        let mut bad = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
        bad["state_ops"][0]["from"] = from;
        assert!(parse(&serde_json::json!({"schema":1,"callbacks":[bad]}).to_string()).is_err());
    }
    Ok(())
}

#[test]
fn first_dragon_source_finale_registers_claims_and_a_linked_wave() -> Result<(), String> {
    let callbacks = load()?;
    let callback = |name: &str| {
        callbacks
            .iter()
            .find(|c| c.key == format!("oteryn:quest-callback/first-dragon-{name}"))
            .ok_or_else(|| format!("missing First Dragon callback {name}"))
    };
    let encounter = callback("source-finale")?
        .effects
        .encounter
        .as_ref()
        .ok_or("source encounter")?;
    let Some(EncounterPhase::WaveSequence(sequence)) = &encounter.phase else {
        return Err("missing wave sequence".into());
    };
    assert!(sequence.waves.iter().any(|wave| wave.linked_health));
    assert!(sequence.waves.iter().any(|wave| wave.morph.is_some()));
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    assert!(
        crate::quest::npc_rules::legacy_defaults(
            catalogue,
            "oteryn:quest.the_first_dragon_quest",
            &crate::quest::published_quest_pins::hash(
                b"4b8694d760896a03fd774cac416fb65bc82f3277affb5a2c208b6742789d431f",
            ),
        )
        .is_some()
    );
    let victory =
        crate::quest::source_deaths::rule("oteryn:quest-transition/first-dragon/source-victory")
            .ok_or("source victory")?;
    assert!(victory.reward_destination.is_some());
    let eligibility = &victory.effects[0].track;
    for name in ["mask", "backpack", "feathers"] {
        let callback = callback(name)?;
        let track = callback
            .effects
            .item_reward_cycle
            .as_deref()
            .ok_or("claim epoch")?;
        assert!(callback.clock_reward_epoch(track));
        let transition = primary_transition(callback)?;
        let now = 1_768_348_800;
        let stored = |stage| std::collections::BTreeMap::from([(eligibility.clone(), stage)]);
        assert_eq!(
            catalogue.evaluate(&transition, &stored(1), now),
            Err(crate::quest::QuestRefusal::StageMismatch)
        );
        let changes = catalogue
            .evaluate(&transition, &stored(2), now)
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            changes
                .iter()
                .any(|change| change.track == track && change.after == now)
        );
        let mut claimed = stored(2);
        claimed.insert(track.into(), now);
        assert_eq!(
            catalogue.evaluate(&transition, &claimed, now + 30),
            Err(crate::quest::QuestRefusal::StageMismatch)
        );
    }
    Ok(())
}
