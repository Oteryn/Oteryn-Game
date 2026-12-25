//! Life and mana effects of quest objects, through the existing player health owner.
use super::*;
use crate::content::ReferenceResistanceKind;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_quests::quest::step_hazards::{self, StepHazard};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use world_callbacks::{Callback, Harm, HarmElement, PlayerVitals};

const fn kinds(element: HarmElement) -> (ReferenceResistanceKind, PlayerHitKind) {
    match element {
        HarmElement::Physical => (ReferenceResistanceKind::Physical, PlayerHitKind::Physical),
        HarmElement::Fire => (ReferenceResistanceKind::Fire, PlayerHitKind::Fire),
        HarmElement::Earth => (ReferenceResistanceKind::Earth, PlayerHitKind::Earth),
        HarmElement::Energy => (ReferenceResistanceKind::Energy, PlayerHitKind::Energy),
        HarmElement::Ice => (ReferenceResistanceKind::Ice, PlayerHitKind::Ice),
        HarmElement::Holy => (ReferenceResistanceKind::Holy, PlayerHitKind::Holy),
        HarmElement::Death => (ReferenceResistanceKind::Death, PlayerHitKind::Death),
    }
}

/// One draw fixed by its occurrence: the same step or command always draws the same value.
pub(in crate::gameplay_transport) fn draw(
    runtime: &ChannelRuntimeV1,
    session: GameSessionId,
    occurrence: &[&[u8]],
    bounds: (i64, i64),
) -> Option<i64> {
    let mut digest = Sha256::new()
        .chain_update(b"oteryn:quest-harm:v1")
        .chain_update(session.as_bytes());
    for part in occurrence {
        digest.update(part);
    }
    let digest = digest.finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    deterministic_decision_u64(
        &root,
        DecisionOccurrenceId::from_bytes(bytes),
        "quest.harm",
        0,
    )
    .ok()
    .map(|value| crate::spell::uniform_draw(value, bounds.0, bounds.1))
}

/// Takes the drawn life from one player after equipment protection.
pub(in crate::gameplay_transport) fn hurt(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    (actor, session): (ExactActorRef, GameSessionId),
    harm: &Harm,
    occurrence: &[u8],
    now_us: u64,
) -> bool {
    let bounds = (i64::from(harm.minimum), i64::from(harm.maximum));
    let Some(raw) = draw(runtime, session, &[occurrence, b"damage"], bounds) else {
        return false;
    };
    let (resistance, kind) = kinds(harm.element);
    let damage = states
        .get(runtime, actor, session)
        .and_then(|state| state.equipped_element_protection(resistance))
        .and_then(|protection| {
            oteryn_gameplay_items::equipment_effects::apply_protection(raw, protection)
        })
        .unwrap_or(raw);
    let Ok(damage) = u32::try_from(damage) else {
        return false;
    };
    states
        .apply_creature_damage_kind(
            runtime,
            actor,
            session,
            damage,
            kind,
            SemanticTimeMicros::from_micros(now_us),
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
        )
        .is_some()
}

/// Publishes the life and mana effect of one fresh commit.
pub(super) fn publish(
    map: &BundleMap,
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    callback: &Callback,
    (command, now_us): (CommandId, u64),
) {
    match callback.effects.vitals {
        None => {}
        Some(PlayerVitals::Refill(_)) => {
            let _ = states.apply_health_gain(runtime, actor, session, u64::MAX);
            let _ = states.apply_mana_gain(runtime, actor, session, u64::MAX);
        }
        Some(PlayerVitals::Harm(harm)) => {
            let at = runtime.read_actor_position(actor).ok();
            let struck = hurt(
                states,
                runtime,
                (actor, session),
                &harm,
                &command.get().to_be_bytes(),
                now_us,
            );
            if struck
                && let Some(effect) = harm.effect
                && let Some(at) = at.and_then(|at| native(at.position()))
            {
                map.facts.emit_movement_effect(at, effect);
            }
        }
    }
}

/// Hurts a player who entered a hazardous tile. `movement` fixes the draws of this step.
pub(in crate::gameplay_transport) fn step_on_hazard(
    states: &mut ChannelSpellStates,
    map: &BundleMap,
    runtime: &ChannelRuntimeV1,
    (actor, session): (ExactActorRef, GameSessionId),
    (at, shown): (TilePos, &[u16]),
    movement: u64,
) -> bool {
    let position = world_callbacks::Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    };
    let hazards = step_hazards::at(position, shown);
    !hazards.is_empty()
        && strike(
            states,
            map,
            runtime,
            (actor, session),
            at,
            &hazards,
            movement,
        )
}

fn strike(
    states: &mut ChannelSpellStates,
    map: &BundleMap,
    runtime: &ChannelRuntimeV1,
    (actor, session): (ExactActorRef, GameSessionId),
    at: TilePos,
    hazards: &[&StepHazard],
    movement: u64,
) -> bool {
    let vocation = states
        .get(runtime, actor, session)
        .and_then(|state| party_transfer::base_vocation(state.source_party_vocation()));
    let mut struck = false;
    for hazard in hazards {
        let mut occurrence = hazard.key.as_bytes().to_vec();
        occurrence.extend_from_slice(&movement.to_be_bytes());
        if hazard.one_in > 1
            && draw(
                runtime,
                session,
                &[&occurrence, b"chance"],
                (1, i64::from(hazard.one_in)),
            ) != Some(1)
        {
            continue;
        }
        let harm = hazard.harm_for(vocation);
        if hurt(
            states,
            runtime,
            (actor, session),
            harm,
            &occurrence,
            movement,
        ) {
            struck = true;
            if let Some(effect) = harm.effect {
                map.facts.emit_movement_effect(at, effect);
            }
        }
    }
    struck
}

/// Keeps the drawn outcome when the rows of one source are bands of one draw. A repeated
/// command draws the same band. A draw outside every band leaves no row.
pub(super) fn choose_band(
    runtime: &ChannelRuntimeV1,
    selected: &mut Vec<&Callback>,
    (session, command): (GameSessionId, u64),
    source: u64,
) {
    let Some(of) = selected
        .iter()
        .find_map(|row| row.effects.chance_band.map(|band| band.of))
    else {
        return;
    };
    let sample = draw(
        runtime,
        session,
        &[&command.to_be_bytes(), &source.to_be_bytes(), b"band"],
        (1, i64::from(of)),
    )
    .and_then(|sample| u8::try_from(sample).ok());
    selected.retain(|row| {
        row.effects
            .chance_band
            .is_none_or(|band| sample.is_some_and(|sample| band.of == of && band.contains(sample)))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::foundation::WorldId;
    use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
    use crate::map::boot::BundleCollisionIndexExt;
    use crate::map::boot::tests::door_world;
    use oteryn_simulation_determinism::SemanticTimeMicros;

    type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

    fn row(band: Option<(u8, u8)>, vitals: Option<PlayerVitals>) -> TestResult<Callback> {
        let mut callback = world_callbacks::load()?
            .into_iter()
            .find(|callback| callback.trigger == Trigger::Use)
            .ok_or("callback")?;
        callback.effects = Default::default();
        callback.key = format!("oteryn:quest-callback/t18/{band:?}");
        callback.effects.chance_band =
            band.map(|(from, to)| world_callbacks::ChanceBand { from, to, of: 3 });
        callback.effects.vitals = vitals;
        Ok(callback)
    }

    /// Crystal actions_oasis_lever_door.lua:44-45 takes exactly 200; actions_fountain.lua:7-8
    /// restores both pools.
    #[test]
    fn a_used_object_hurts_and_refills_its_player_once_per_publication() -> TestResult<()> {
        let world = door_world()?;
        let mut world_id = [1; 16];
        (world_id[6], world_id[8]) = (0x70, 0x80);
        let room = crate::content::qualify_native_entry_room(WorldId::decode(&world_id)?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            return Err("bundle cells".into());
        };
        let map = index.map();
        let (runtime, actor, session) = runtime_with_player(0x71);
        let mut states = ChannelSpellStates::default();
        states.initialize(
            &runtime,
            actor,
            session,
            crate::spell::cast::CharacterCastFacts {
                max_health: 500,
                ..FACTS
            },
            (0, 0),
            SemanticTimeMicros::from_micros(0),
        );
        let pools = |states: &ChannelSpellStates| {
            states
                .get(&runtime, actor, session)
                .map(|state| (state.health, state.vitals().mana))
        };
        let full = pools(&states).ok_or("player")?;
        let command = (CommandId::new(7).map_err(|error| format!("{error:?}"))?, 1);
        let harm = PlayerVitals::Harm(Harm {
            element: HarmElement::Physical,
            minimum: 200,
            maximum: 200,
            effect: Some(3),
        });
        let use_row = |vitals, states: &mut ChannelSpellStates| -> TestResult<()> {
            publish(
                map,
                &runtime,
                states,
                (actor, session),
                &row(None, vitals)?,
                command,
            );
            Ok(())
        };
        use_row(None, &mut states)?;
        assert_eq!(pools(&states), Some(full));
        use_row(Some(harm), &mut states)?;
        let hurt = pools(&states).ok_or("hurt")?;
        assert_eq!(u64::from(full.0) - u64::from(hurt.0), 200);
        use_row(Some(PlayerVitals::Refill(true)), &mut states)?;
        let facts = states
            .get(&runtime, actor, session)
            .ok_or("player")?
            .character_facts();
        assert_eq!(pools(&states), Some((facts.max_health, facts.max_mana)));
        Ok(())
    }

    /// Crystal movements_fire_tile.lua:3,48-50: a druid (FACTS) pays 100 here and not the 150
    /// of the others; movements_area_damage.lua:9 hurts about one step in 24.
    #[test]
    fn an_entered_hazard_hurts_by_vocation_and_chance() -> TestResult<()> {
        let world = door_world()?;
        let mut world_id = [1; 16];
        (world_id[6], world_id[8]) = (0x70, 0x80);
        let room = crate::content::qualify_native_entry_room(WorldId::decode(&world_id)?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            return Err("bundle cells".into());
        };
        let (runtime, actor, session) = runtime_with_player(0x73);
        let hazard = |one_in: u8| {
            serde_json::from_value::<StepHazard>(serde_json::json!({
                "key": "oteryn:step-hazard/t18", "appearance": 918, "one_in": one_in,
                "harm": {"element": "physical", "minimum": 150, "maximum": 150},
                "vocation": {"vocation": "druid", "harm":
                    {"element": "fire", "minimum": 100, "maximum": 100}},
                "sources": ["fixture"]
            }))
        };
        let at = TilePos {
            x: 1,
            y: 1,
            floor: -7,
        };
        let step = |hazard: &StepHazard, movement: u64| -> TestResult<u32> {
            let mut states = ChannelSpellStates::default();
            let before = states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    FACTS,
                    (0, 0),
                    SemanticTimeMicros::from_micros(0),
                )
                .ok_or("player")?
                .health;
            let map = index.map();
            strike(
                &mut states,
                map,
                &runtime,
                (actor, session),
                at,
                &[hazard],
                movement,
            );
            let after = states.get(&runtime, actor, session).ok_or("player")?.health;
            Ok(before - after)
        };
        assert_eq!(step(&hazard(1)?, 1)?, 100);
        let rare = hazard(24)?;
        let mut hits = 0;
        for movement in 1..=960 {
            hits += u32::from(step(&rare, movement)? != 0);
        }
        assert!((15..=75).contains(&hits), "{hits}");
        Ok(())
    }

    #[test]
    fn a_repeated_command_draws_the_same_single_band() -> TestResult<()> {
        let (runtime, _, session) = runtime_with_player(0x72);
        let rows = [row(Some((1, 1)), None)?, row(Some((2, 3)), None)?];
        let choose = |command| {
            let mut selected = rows.iter().collect::<Vec<_>>();
            choose_band(&runtime, &mut selected, (session, command), 9);
            selected
                .iter()
                .map(|row| row.key.clone())
                .collect::<Vec<_>>()
        };
        let mut wins = 0;
        for command in 1..=600 {
            let chosen = choose(command);
            assert_eq!(chosen.len(), 1);
            assert_eq!(chosen, choose(command));
            wins += u32::from(chosen[0] == rows[0].key);
        }
        // One in three.
        assert!((130..=270).contains(&wins), "{wins}");
        Ok(())
    }
}
