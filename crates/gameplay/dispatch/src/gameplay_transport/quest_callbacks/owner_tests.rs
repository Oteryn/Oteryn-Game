use super::*;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::actor_spell::tests::{
    FACTS, runtime_with_capacity, runtime_with_player,
};
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
use world_callbacks::{ConditionEffect, QuestCondition};

#[test]
fn quest_condition_owner_applies_condition() -> Result<(), String> {
    let effects: world_callbacks::CallbackEffects = serde_json::from_value(serde_json::json!({
        "condition": {"apply": {"Outfit": {"duration_ms": 2000, "look_type": 33}}}
    }))
    .map_err(|error| error.to_string())?;
    let Some(ConditionEffect::Apply(QuestCondition::Outfit {
        duration_ms: Some(duration_ms),
        look_type,
        ..
    })) = effects.condition
    else {
        return Err("expected the Bigfoot g-ray outfit".into());
    };
    let (mut runtime, actor, session) = runtime_with_player(113);
    runtime
        .initialize_first_entry_position(actor)
        .map_err(|error| format!("{error:?}"))?;
    let mut states = ChannelSpellStates::default();
    let now = SemanticTimeMicros::from_micros(0);
    states
        .initialize(&runtime, actor, session, FACTS, (0, 0), now)
        .ok_or("player state")?;
    let command = |ordinal| {
        CommandId::new(ordinal)
            .map(|id| QuestCause::Step(CommandRef::new(session, id)))
            .map_err(|error| format!("{error:?}"))
    };
    let key = "oteryn:quest-callback/bigfoot-g-ray";
    let definition = ConditionDefinition::new(
        key,
        1,
        ConditionValues::Outfit {
            look_type,
            duration_ms,
        },
    )
    .ok_or("timed outfit")?;
    let application = condition::PreparedCondition::Apply(Box::new(definition));
    assert!(
        states
            .get(&runtime, actor, session)
            .ok_or("player state")?
            .owned_conditions()
            .instances()
            .is_empty()
    );
    condition::publish(&runtime, &mut states, actor, command(1)?, &application, now)
        .ok_or("apply quest outfit")?;
    let conditions = states
        .get(&runtime, actor, session)
        .ok_or("player state")?
        .owned_conditions();
    let expires = u64::from(duration_ms) * 1_000;
    assert_eq!(conditions.outfit_at(expires - 1), Some(look_type));
    assert_eq!(conditions.outfit_at(expires), None);

    let removal = condition::prepare(
        key,
        &ConditionEffect::Remove(world_callbacks::QuestConditionKind::Outfit),
        None,
        runtime.content_pin().server_artifact_digest(),
    )
    .ok_or("prepare outfit removal")?;
    condition::publish(&runtime, &mut states, actor, command(2)?, &removal, now)
        .ok_or("remove quest outfit")?;
    assert!(
        states
            .get(&runtime, actor, session)
            .ok_or("player state")?
            .owned_conditions()
            .instances()
            .is_empty()
    );
    Ok(())
}

#[test]
fn quest_creature_removal_owner_removes() -> Result<(), String> {
    let effects: world_callbacks::CallbackEffects = serde_json::from_value(serde_json::json!({
        "creature_removal": {
            "minimum": {"x": 32417, "y": 32507, "floor": -7},
            "maximum": {"x": 32461, "y": 32539, "floor": -7}
        }
    }))
    .map_err(|error| error.to_string())?;
    let removal = effects.creature_removal.ok_or("Drume room")?;
    let (mut runtime, actor, session) = runtime_with_capacity(114, 6);
    let center = Position {
        x: 32439,
        y: 32523,
        floor: -7,
    };
    runtime
        .initialize_pinned_test_position(actor, local(removal.minimum))
        .map_err(|error| format!("{error:?}"))?;
    let key = "oteryn:creature.lion_commander";
    let add = |runtime: &mut ChannelRuntimeV1, at| {
        runtime
            .admit_encounter_actor(key, i64::from(FACTS.max_health), local(at))
            .map_err(|error| format!("{error:?}"))
    };
    let in_room = add(&mut runtime, center)?;
    let boundary = add(&mut runtime, removal.maximum)?;
    let outside = add(
        &mut runtime,
        Position {
            x: removal.maximum.x + 1,
            ..center
        },
    )?;
    let other_floor = add(
        &mut runtime,
        Position {
            floor: center.floor + 1,
            ..center
        },
    )?;
    let death_counts = runtime.encounter_fixture_death_counts();

    creature_removal::publish(&mut runtime, &removal);

    assert!(!runtime.contains_live_creature(in_room));
    assert!(!runtime.contains_live_creature(boundary));
    assert!(runtime.contains_live_creature(outside));
    assert!(runtime.contains_live_creature(other_floor));
    assert!(runtime.player_control_facts(actor, session).is_ok());
    assert_eq!(runtime.encounter_fixture_death_counts(), death_counts);
    Ok(())
}
