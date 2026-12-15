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

#[test]
fn clocked_transfer_evaluates_both_reward_branches() -> Result<(), String> {
    use std::collections::BTreeMap;
    let track = "oteryn:quest-progress/clock-test/last-mint";
    let document = serde_json::json!({"schema":1,"callbacks":[{
        "key":"oteryn:quest-callback/clocked-transfer-test","quest":"oteryn:quest.clock_test",
        "trigger":"use","selector":{"native":{"position":{"x":100,"y":100,"floor":-7},
            "appearance":2772,"ordinal":1}},
        "teleport":{"x":101,"y":100,"floor":-7},
        "reversible":false,"passages":[],"storage":[],"offerings":[],
        "return_on_failure":false,"requires_world_admission":true,
        "state_operations":[{"track":track,"from":{"kind":"elapsed_at_least","seconds":61},
            "effect":{"kind":"set_now"}}],
        "success_message":"Found it.",
        "effects":{"item_reward":{"item":"oteryn:item.tibia.i36813","count":1,
            "contents":[{"item":"oteryn:item.tibia.i36810","count":1}]},
            "item_reward_per_use":true,
            "item_reward_cooldown":{"track":track,"empty_message":"Empty."}},
        "sources":["crystal:201189f871d23597b82caf88fd611454a2ddefb8:test"]
    }]});
    let callbacks = parse(&document.to_string())?;
    let callback = callbacks.first().ok_or("callback")?;
    let empty = QuestStateCatalogue::new("clock-test", vec![], vec![])
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = extend_callbacks(empty, &callbacks)?;
    let transition = primary_transition(callback)?;
    for (stored, now, expected) in [
        (BTreeMap::new(), 100, 100),
        (BTreeMap::from([(track.to_owned(), 100)]), 160, 100),
        (BTreeMap::from([(track.to_owned(), 100)]), 161, 161),
        (BTreeMap::from([(track.to_owned(), 200)]), 161, 200),
    ] {
        let changes = catalogue
            .evaluate(&transition, &stored, now)
            .map_err(|error| format!("{error:?}"))?;
        let change = changes.first().ok_or("clock change")?;
        assert_eq!(change.after, expected);
        assert_eq!(
            callback.committed_message(&changes),
            Some(if change.before == expected {
                "Empty."
            } else {
                "Found it."
            })
        );
    }
    for field in ["teleport", "state_operations", "requires_world_admission"] {
        let mut invalid = document.clone();
        invalid["callbacks"][0]
            .as_object_mut()
            .ok_or("callback object")?
            .remove(field);
        assert!(parse(&invalid.to_string()).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn galthen_tree_uses_the_registered_clocked_transfer() -> Result<(), String> {
    let callbacks = load()?;
    let tree = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/galthen-tree")
        .ok_or("tree callback")?;
    assert!(super::per_use_reward::admitted_cooldown(tree));
    let reward = tree.item_reward().as_ref().ok_or("tree reward")?;
    assert_eq!(reward.item, "oteryn:item.tibia.i36813");
    assert!(matches!(reward.contents.as_slice(), [child]
        if child.item == "oteryn:item.tibia.i36810" && child.count == 1));
    assert!(matches!(tree.state_operations.as_slice(), [clock]
    if clock.from == crate::quest::reward_callbacks::StateCondition::ElapsedAtLeast {
        seconds: 30 * 24 * 60 * 60 + 1
    }));
    let transition = primary_transition(tree)?;
    assert!(crate::quest::admission_binding::validate(&transition, true).is_ok());
    assert!(crate::quest::admission_binding::validate(&transition, false).is_err());
    Ok(())
}

#[test]
fn cradle_battle_has_four_antennae_and_doctor_marrow() -> Result<(), String> {
    let battle = load()?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-callback/cradle-of-monsters-battle-lever")
        .and_then(|c| c.effects.encounter.clone())
        .ok_or("Cradle battle")?;
    assert_eq!(
        battle
            .monsters
            .iter()
            .filter(|m| m.creature == "oteryn:creature.antenna")
            .count(),
        4
    );
    assert!(
        battle
            .monsters
            .iter()
            .any(|m| m.creature == "oteryn:creature.doctor_marrow")
    );
    assert!(battle.phase.is_some());
    Ok(())
}

#[test]
fn q115_zelos_lever_binds_the_five_ritual_bosses() -> Result<(), String> {
    let rows = load()?;
    let battle = rows
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/questpc7-grave-zelos-lever")
        .and_then(|row| row.effects.encounter.as_ref())
        .ok_or("King Zelos lever")?;
    assert!(battle.phase.is_some());
    for name in [
        "king_zelos",
        "rewar_the_bloody",
        "nargol_the_impaler",
        "magnor_mournbringer",
        "the_red_knight",
    ] {
        assert!(
            battle
                .monsters
                .iter()
                .any(|m| m.creature == format!("oteryn:creature.{name}")),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn q115_yakchal_ritual_has_timed_spawn() -> Result<(), String> {
    let rows = load()?;
    let ritual = rows
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/ice-islands/awaken-yakchal")
        .ok_or("Yakchal ritual")?;
    let shape = serde_json::to_value(ritual).map_err(|e| e.to_string())?;
    let effect = &shape["effects"]["shared_ritual"];
    assert_eq!(effect["first"]["creature"], "oteryn:creature.yakchal");
    assert!(
        effect["waves"]
            .as_array()
            .is_some_and(|waves| !waves.is_empty())
    );
    Ok(())
}

#[test]
fn q115_norest_miniboss_offerings_require_selected_items() -> Result<(), String> {
    let rows = load()?;
    let mut offered = rows.iter().filter(|row| {
        row.key
            .starts_with("oteryn:quest-callback/shared-offering/nrwicked/")
    });
    assert_eq!(offered.clone().count(), 3);
    assert!(offered.all(|row| {
        row.item_on_target
            .as_ref()
            .is_some_and(|tool| tool.selected_instance)
    }));
    Ok(())
}

#[test]
fn q115_ferumbras_shell_uses_linked_guardian_phase() -> Result<(), String> {
    let row = crate::quest::death_objectives::load()?
        .iter()
        .find(|row| row.creature == "oteryn:creature.ferumbras_mortal_shell")
        .ok_or("Ferumbras shell")?;
    let shape = serde_json::to_value(row).map_err(|e| e.to_string())?;
    assert_eq!(shape["guardian"]["phase"], "ferumbras");
    Ok(())
}

#[test]
fn q115_ratmiral_damage_has_rascoohan_base_grant() -> Result<(), String> {
    let rule=crate::quest::source_deaths::rule("oteryn:quest-transition/crystalserver/quest/u12_60/apirates_tail/ratmiral_killed/creature_event_1").ok_or("Ratmiral credit")?;
    assert_eq!(
        rule.base_outfit.as_deref(),
        Some("oteryn:outfit.rascoohan/quest-grant/0")
    );
    Ok(())
}

#[test]
fn q115_forgotten_lloyd_uses_a_rebirth_phase() -> Result<(), String> {
    let rows = load()?;
    let lever = rows
        .iter()
        .find(|r| r.key.ends_with("/questpc7-forgotten-lloyd-lever"))
        .ok_or("Lloyd lever")?;
    let phase = serde_json::to_value(&lever.effects.encounter).map_err(|e| e.to_string())?;
    assert_eq!(phase["phase"]["rebirth"]["boss"], "oteryn:creature.lloyd");
    Ok(())
}

#[test]
fn q115_pilgrimage_binds_blessing_purchases() -> Result<(), String> {
    let binding: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/qmech-m01c-pilgrimage.json"
    ))
    .map_err(|e| e.to_string())?;
    let text = binding.to_string();
    assert!(text.contains("blessing_purchase"));
    assert!(text.contains("blessing_turn_in"));
    Ok(())
}

#[test]
fn q115_key_forge_requires_selected_carried_targets() -> Result<(), String> {
    let rows = load()?;
    let transforms = rows
        .iter()
        .filter(|c| {
            c.key.contains("/hidden-threats/")
                && serde_json::to_value(&c.effects)
                    .is_ok_and(|v| v.get("carried_target_transform").is_some())
        })
        .collect::<Vec<_>>();
    assert!(!transforms.is_empty());
    assert!(transforms.iter().all(|c| {
        c.item_on_target
            .as_ref()
            .is_some_and(|i| i.selected_instance)
    }));
    Ok(())
}
#[test]
fn q115_calassa_dive_rejects_unequipped_players() -> Result<(), String> {
    let rows = load()?;
    let dive = rows
        .iter()
        .find(|c| c.key.ends_with("/explorer-society-calassa-dive"))
        .ok_or("Calassa dive")?;
    assert!(dive.return_on_failure && dive.character_requirements.is_some());
    Ok(())
}
#[test]
fn q115_banshee_blood_offering_checks_the_fluid() -> Result<(), String> {
    let rows = load()?;
    let fourth = rows
        .iter()
        .find(|c| c.key.ends_with("/banshees-fourth-seal"))
        .ok_or("fourth seal")?;
    let effects = serde_json::to_value(&fourth.effects).map_err(|e| e.to_string())?;
    assert!(effects["offering_fluid_subtype"].is_number());
    assert_eq!(effects["offering_accepts_splash"], true);
    Ok(())
}
#[test]
fn q115_cb2_timed_item_placement() -> Result<(), String> {
    let rows = load()?;
    let row = rows
        .iter()
        .find(|c| c.key.ends_with("/thieves-guild-cathedral-note"))
        .ok_or("thieves-guild-cathedral-note")?;
    assert!(
        serde_json::to_string(row)
            .unwrap()
            .contains("timed_item_placement")
    );
    Ok(())
}
#[test]
fn q115_cb2_ground_conversion() -> Result<(), String> {
    let rows = load()?;
    let row = rows
        .iter()
        .find(|c| c.key.ends_with("/outlaw-camp-power-burn"))
        .ok_or("outlaw-camp-power-burn")?;
    assert!(
        serde_json::to_string(row)
            .unwrap()
            .contains("ground_conversion")
    );
    Ok(())
}
#[test]
fn q115_cb2_step_requirements() -> Result<(), String> {
    let rows = load()?;
    let row = rows
        .iter()
        .find(|c| c.key.ends_with("/troll-sabotage/jump-north"))
        .ok_or("troll-sabotage/jump-north")?;
    assert!(
        serde_json::to_string(row)
            .unwrap()
            .contains("step_requirements")
    );
    Ok(())
}
#[test]
fn q115_cb2_wave() -> Result<(), String> {
    let rows = load()?;
    let row = rows
        .iter()
        .find(|c| c.key.ends_with("/demon-oak/begin-cut/bird"))
        .ok_or("demon-oak/begin-cut/bird")?;
    assert!(serde_json::to_string(row).unwrap().contains("wave"));
    Ok(())
}
#[test]
fn q115_cb2_destination() -> Result<(), String> {
    let rows = load()?;
    let row = rows
        .iter()
        .find(|c| c.key.ends_with("/demon-helmet-lever"))
        .ok_or("demon-helmet-lever")?;
    assert!(serde_json::to_string(row).unwrap().contains("destination"));
    Ok(())
}
#[test]
fn q115_cb2_outfit_addon() -> Result<(), String> {
    let rows = load()?;
    let row = rows
        .iter()
        .find(|c| c.key.ends_with("/calassa-comb-door"))
        .ok_or("calassa-comb-door")?;
    assert!(serde_json::to_string(row).unwrap().contains("outfit_addon"));
    Ok(())
}
