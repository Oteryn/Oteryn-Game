use super::*;

#[test]
fn koshei_tomb_seal_shares_the_active_reward_door_track_with_its_exact_owner() -> Result<(), String>
{
    let source = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let seal = catalogue
        .transition(super::super::koshei_amulet::TOMB_SEAL)
        .ok_or("authored Koshei tomb seal")?;
    validate_for_catalogue(catalogue, seal, false)?;
    assert!(validate_for_catalogue(catalogue, seal, true).is_err());

    let mut alias = seal.clone();
    alias.key.push_str("-alias");
    assert!(validate_for_catalogue(catalogue, &alias, false).is_err());
    let mut changed = seal.clone();
    changed
        .effects
        .retain(|effect| effect.track == super::super::koshei_amulet::TRACK);
    assert!(validate_for_catalogue(catalogue, &changed, false).is_err());
    Ok(())
}

#[test]
fn makeshift_item_uses_share_the_track_the_reconciliation_npc_protects() -> Result<(), String> {
    let source = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    for key in [
        reward_callbacks::MAKESHIFT_BASE_USE,
        reward_callbacks::MAKESHIFT_FINAL_USE,
    ] {
        let used = catalogue.transition(key).ok_or(key)?;
        validate_for_catalogue(catalogue, used, false)?;

        let mut alias = used.clone();
        alias.key.push_str("-alias");
        assert!(validate_for_catalogue(catalogue, &alias, false).is_err());
    }
    Ok(())
}

#[test]
fn podzilla_stages_share_the_journey_opened_by_gunthers_acceptance() -> Result<(), String> {
    let source = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    for (key, world) in [
        ("oteryn:quest-reward/podzilla/accept", false),
        ("oteryn:quest-reward/podzilla/passage", false),
        ("oteryn:quest-reward/podzilla/leader", false),
        ("oteryn:quest-callback/podzilla/landfall", true),
    ] {
        let stage = catalogue.transition(key).ok_or(key)?;
        validate_for_catalogue(catalogue, stage, world)?;

        let mut alias = stage.clone();
        alias.key.push_str("-alias");
        assert!(validate_for_catalogue(catalogue, &alias, world).is_err());
    }
    Ok(())
}

#[test]
fn death_objectives_keep_their_exact_registered_operations() -> Result<(), String> {
    let source = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    for objective in super::super::death_objectives::load()? {
        let transition = source
            .catalogue()
            .transition(&objective.key)
            .ok_or("canonical death objective")?;
        assert_eq!(transition, &objective.transition());
        validate_for_catalogue(source.catalogue(), transition, false)?;
        let mut stripped = transition.clone();
        stripped.effects[0].from = super::super::QuestComparison::Any;
        assert!(validate_for_catalogue(source.catalogue(), &stripped, false).is_err());
    }
    Ok(())
}

#[test]
fn embedded_reward_operations_match_their_registered_owners() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("owner-consistency")
        .map_err(|error| format!("{error:?}"))?;
    for callback in reward_callbacks::load()? {
        let catalogue = lowered.catalogue();
        let transition = catalogue.transition(&callback.key);
        let expected = reward_callbacks::primary_transition(&callback)?;
        if reward_callbacks::phantom_army_source_only(&callback.key) {
            assert!(
                transition.is_none(),
                "held source callback {}",
                callback.key
            );
            assert_eq!(
                validate_for_catalogue(catalogue, &expected, false),
                Err("Phantom Army source callback is held".into())
            );
            continue;
        }
        let transition = transition.ok_or_else(|| format!("missing reward {}", callback.key))?;
        assert_eq!(*transition, expected, "{}", callback.key);
        validate(transition, callback.world_claim.is_some())?;
        if callback.world_claim.is_some() {
            assert!(
                validate(transition, false).is_err(),
                "World claim requires its registered context: {}",
                callback.key
            );
        }
    }
    Ok(())
}

#[test]
fn kesar_final_report_keeps_exact_gate_and_rejects_stripped_aliases() -> Result<(), String> {
    let source = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let original = source
        .catalogue()
        .transition(super::super::hero_of_bounac::COMPLETE)
        .ok_or("canonical Kesar final report")?;
    assert_eq!(original, &super::super::hero_of_bounac::transition());
    validate_for_catalogue(source.catalogue(), original, false)?;

    let mut changed = original.clone();
    changed.effects[0].from = super::super::QuestComparison::Any;
    assert!(validate(&changed, false).is_err());
    let mut changed = original.clone();
    changed.effects[0].effect = QuestEffectKind::Set(6);
    assert!(validate(&changed, false).is_err());
    let mut changed = original.clone();
    changed.completes = false;
    assert!(validate(&changed, false).is_err());
    let mut changed = original.clone();
    changed.key.push_str("-alias");
    assert!(validate(&changed, false).is_err());
    changed.effects.remove(0);
    assert!(
        validate(&changed, false).is_err(),
        "stripping the mission gate cannot open Augustin's door"
    );
    Ok(())
}

#[test]
fn specialized_altar_owner_preserves_the_registered_increment() -> Result<(), String> {
    let mut transition =
        world_callbacks::primary_transition(&super::super::rotten_blood::altar_callback())?;
    transition.effects[0].effect = QuestEffectKind::Add(1);
    validate(&transition, true)?;
    assert!(validate(&transition, false).is_err());
    transition.effects[0].effect = QuestEffectKind::Set(1);
    assert!(validate(&transition, true).is_err());
    Ok(())
}

#[test]
fn canonical_trial_stages_can_reset_protected_native_counters() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    let mut checked = 0;
    for callback in callbacks
        .iter()
        .filter(|callback| callback.key.contains("l12-"))
    {
        let original = reward_callbacks::primary_transition(callback)?;
        validate(&original, false)?;
        let mut changed = original;
        changed.completes = !changed.completes;
        assert!(validate(&changed, false).is_err());
        checked += 1;
    }
    assert!(
        checked >= 3,
        "all chosen trial programmes retain exact owners"
    );
    Ok(())
}

#[test]
fn native_deaths_keep_their_exact_registered_counter_operation() -> Result<(), String> {
    for counter in super::super::native_kills::counters() {
        let original = counter.transition();
        validate(&original, false)?;
        assert!(!original.effects.is_empty());
        // Terminal settlements can have one effect; every registered
        // operation, including the gate of an ordinary counter, is exact.
        for index in 0..original.effects.len() {
            let mut changed = original.clone();
            changed.effects[index].effect = QuestEffectKind::Add(2);
            assert_ne!(
                changed.effects[index].effect,
                original.effects[index].effect
            );
            assert!(validate(&changed, false).is_err());
        }
        let mut alias = original;
        alias.key.push_str("-shadow");
        assert!(validate(&alias, false).is_err());
    }
    Ok(())
}

#[test]
fn monotone_effect_cannot_replace_or_strip_a_registered_physical_operation() -> Result<(), String> {
    let callback = world_callbacks::load()?
        .into_iter()
        .find(|c| c.key.ends_with("/paradox-food-four"))
        .ok_or("physical consumer")?;
    let original = world_callbacks::primary_transition(&callback)?;
    let QuestEffectKind::AddWithBinding { binding, .. } = original.effects[0].effect else {
        return Err("bound source operation".into());
    };
    let mut changed = original.clone();
    changed.effects[0].effect = QuestEffectKind::RaiseToWithBinding { value: 1, binding };
    assert!(
        validate(&changed, true).is_err(),
        "copied binding does not authorize a different effect"
    );
    changed.key.push_str("-shadow");
    assert!(
        validate(&changed, true).is_err(),
        "unregistered bound raise is refused"
    );
    changed.effects[0].effect = QuestEffectKind::RaiseTo(1);
    assert!(
        validate(&changed, true).is_err(),
        "stripping the raise binding cannot release track ownership"
    );
    Ok(())
}

#[test]
fn physical_owner_checks_context_and_complete_operation() -> Result<(), String> {
    let callback = world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("/paradox-food-four"))
        .ok_or("physical consumer")?;
    let original = world_callbacks::primary_transition(&callback)?;
    assert!(matches!(
        original.effects[0].effect,
        QuestEffectKind::AddWithBinding { delta: 1, .. }
    ));
    assert!(validate(&original, false).is_err());
    validate(&original, true)?;
    let mut changed = original.clone();
    changed.completes = true;
    assert!(validate(&changed, true).is_err());
    let mut changed = original;
    changed.key.push_str("-shadow");
    changed.effects[0].effect = QuestEffectKind::Add(1);
    assert!(validate(&changed, true).is_err());
    Ok(())
}

#[test]
fn registered_track_cannot_be_renamed_and_stripped() -> Result<(), String> {
    let callback = reward_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-reward/l6-paradox-oldrak")
        .ok_or("gated consumer")?;
    let original = reward_callbacks::primary_transition(&callback)?;
    validate(&original, false)?;
    let mut changed = original.clone();
    changed.key = "oteryn:quest-transition/fixture-shadow".into();
    for effect in &mut changed.effects {
        if let QuestEffectKind::SetWithBinding { value, .. } = effect.effect {
            effect.effect = QuestEffectKind::Set(value);
        }
    }
    assert!(validate(&changed, false).is_err());
    changed.effects[0].effect = QuestEffectKind::Add(0);
    changed.completes = true;
    assert!(
        validate(&changed, false).is_err(),
        "an alias cannot pin or complete bound state through a no-op"
    );
    let mut changed = original;
    changed.effects[0].from = super::super::QuestComparison::Between(-10, 10);
    assert!(
        validate(&changed, false).is_err(),
        "bound bytes alone do not authorize altered conditions"
    );
    Ok(())
}
#[test]
fn room_progress_is_bound_while_source_timer_keeps_its_owner() -> Result<(), String> {
    let callback = world_callbacks::load()?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-callback/ancient-tombs-diprath-room")
        .ok_or("room owner")?;
    let room = world_callbacks::primary_transition(&callback)?;
    assert!(matches!(
        room.effects[0].effect,
        QuestEffectKind::RaiseToWithBinding { value: 3, .. }
    ));
    assert!(
        validate(&room, false).is_err(),
        "room progress requires physical context"
    );
    validate(&room, true)?;
    let mut shadow = room.clone();
    shadow.key.push_str("-shadow");
    shadow.effects[0].effect = QuestEffectKind::RaiseTo(3);
    assert!(
        validate(&shadow, true).is_err(),
        "renaming and stripping cannot release timer track ownership"
    );
    let timer = super::super::timers::recipe("oteryn:quest-timer/ancient-tombs-diprath-treasure")
        .ok_or("timer owner")?
        .transition();
    assert_eq!(room.effects[0].track, timer.effects[0].track);
    validate(&timer, false)?;
    Ok(())
}
#[test]
fn collector_shared_world_operations_keep_their_canonical_owner() -> Result<(), String> {
    let empty = super::super::QuestStateCatalogue::new("collector-owner", Vec::new(), Vec::new())
        .map_err(|error| format!("{error:?}"))?;
    let source = super::super::shared_world_progress::extend(empty)?;
    let mut checked = 0;
    for callback in super::super::shared_world_progress::callbacks() {
        if let Some(operation) = source.transition(&callback.key) {
            checked += 1;
            validate(operation, true).map_err(|error| format!("{}: {error}", callback.key))?;
            assert!(validate(operation, false).is_err());
            let mut shadow = operation.clone();
            shadow.effects[0].effect = QuestEffectKind::Set(999);
            assert!(validate(&shadow, true).is_err());
        }
    }
    assert_eq!(
        checked, 6,
        "five tool objectives plus the hatchling counter"
    );
    let fluid = super::super::shared_world_progress::callbacks()
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-callback/hive-native-fluid-preparation")
        .ok_or("fluid source callback")?;
    // Fluid preparation keeps its ordinary Set(0), rather than a specialized increment.
    validate(&world_callbacks::primary_transition(&fluid)?, true)?;
    Ok(())
}
#[test]
fn dialogue_stages_beside_world_bound_missions_keep_their_owner() -> Result<(), String> {
    let source = super::super::loader::load_embedded_quest_state("dialogue-owner")
        .map_err(|error| format!("{error:?}"))?;
    let stages = super::super::dark_trails::transitions(&super::super::dark_trails::load()?)?
        .into_iter()
        .chain(super::super::isle_of_evil::transitions()?);
    let mut shared = 0;
    for stage in stages {
        let live = source
            .catalogue()
            .transition(&stage.key)
            .ok_or("dialogue stage")?;
        validate_for_catalogue(source.catalogue(), live, false)
            .map_err(|error| format!("{}: {error}", stage.key))?;
        let mut alias = stage;
        alias.key.push_str("-alias");
        shared += u32::from(validate_for_catalogue(source.catalogue(), &alias, false).is_err());
    }
    assert!(
        shared >= 7,
        "{shared} stages share a World-bound mission track"
    );
    Ok(())
}
#[test]
fn galthen_native_targets_stay_protected_without_owning_authored_predecessors() -> Result<(), String>
{
    for stage in ["s5", "s8"] {
        let key =
            format!("oteryn:quest-transition/chosen-source/adventures_of_galthen_quest/{stage}");
        let counter =
            super::super::native_kills::counter(&key).ok_or("selected Galthen counter")?;
        let canonical = counter.transition();
        super::validate(&canonical, false)?;
        let mut setup = canonical.clone();
        setup.key = format!("oteryn:quest-transition/fixture/galthen-predecessor-{stage}");
        setup.effects = vec![super::super::QuestEffect {
            track: counter.gate.into(),
            from: super::super::QuestComparison::Eq(0),
            effect: super::super::QuestEffectKind::Set(1),
        }];
        super::validate(&setup, false)?;
        setup.effects[0].track = counter.track.into();
        assert!(
            super::validate(&setup, false).is_err(),
            "unbound aliases cannot write a native kill counter"
        );
        let mut stripped = canonical;
        stripped.effects.remove(0);
        assert!(
            super::validate(&stripped, false).is_err(),
            "canonical name cannot strip its predecessor proof"
        );
    }
    Ok(())
}
