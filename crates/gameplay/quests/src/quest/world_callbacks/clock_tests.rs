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
fn lions_rock_fountain_lowers_to_tibia_tales_and_uses_a_personal_clock() -> Result<(), String> {
    let callback = load()?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-callback/lions-rock/fountain")
        .ok_or("fountain must be reachable from the shipped world registry")?;
    assert_eq!(callback.quest, "oteryn:quest.tibia_tales");
    let transition = primary_transition(&callback)?;
    let catalogue = extend_callbacks(
        QuestStateCatalogue::new("lions-fountain-test", vec![], vec![])
            .map_err(|e| format!("{e:?}"))?,
        &[callback],
    )?;
    let now = 1_700_000_000;
    let clock = transition.effects.last().ok_or("cooldown effect")?;
    let journal = crate::quest::lions_rock::QUESTLINE;
    let mut tracks = BTreeMap::from([(journal.into(), 10), (clock.track.clone(), now - 86_400)]);
    assert_eq!(
        catalogue.evaluate(&transition, &tracks, now),
        Err(crate::quest::QuestRefusal::StageMismatch)
    );
    tracks.insert(clock.track.clone(), now - 86_401);
    let changes = catalogue
        .evaluate(&transition, &tracks, now)
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        changes
            .iter()
            .any(|change| change.track == journal && change.after == 11)
    );
    assert!(
        changes
            .iter()
            .any(|change| change.track == clock.track && change.after == now)
    );
    Ok(())
}

#[test]
fn lions_rock_fountain_pool_excludes_only_the_heart_for_noble_lion_owners() -> Result<(), String> {
    let callback = load()?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-callback/lions-rock/fountain")
        .ok_or("fountain")?;
    let ordinary = callback.item_reward().as_ref().ok_or("ordinary reward")?;
    let pool = callback
        .effects
        .mount_filtered_rewards
        .as_ref()
        .ok_or("reward pool")?;
    assert_eq!(pool.mount, "oteryn:content.mount.noble_lion");
    let seven: BTreeSet<_> = pool.eligible_items(ordinary, false).collect();
    let six: BTreeSet<_> = pool.eligible_items(ordinary, true).collect();
    assert_eq!(seven.len(), 7);
    assert_eq!(six.len(), 6);
    assert_eq!(
        seven.difference(&six).copied().collect::<Vec<_>>(),
        ["oteryn:item.tibia.i21439"]
    );
    let mut duplicate = callback.clone();
    duplicate
        .effects
        .mount_filtered_rewards
        .as_mut()
        .ok_or("reward pool")?
        .alternatives[0]
        .item = ordinary.item.clone();
    assert!(validate_callbacks(&[duplicate]).is_err());
    let mut unclocked = callback;
    unclocked.state_operations.clear();
    assert!(validate_callbacks(&[unclocked]).is_err());
    Ok(())
}
