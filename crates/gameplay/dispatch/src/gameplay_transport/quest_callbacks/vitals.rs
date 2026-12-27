//! Life and mana effects of quest objects, through the existing player health owner.
use super::*;
use crate::content::ReferenceResistanceKind;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::paced_movement::special_movement::tile_entries;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, DamageSchedule,
};
use oteryn_gameplay_quests::quest::step_hazards::{
    self, StepArming, StepHazard, StepOutfit, StepPoison,
};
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
    let (resistance, _) = kinds(harm.element);
    let damage = states
        .get(runtime, actor, session)
        .and_then(|state| state.equipped_element_protection(resistance))
        .and_then(|protection| {
            oteryn_gameplay_items::equipment_effects::apply_protection(raw, protection)
        })
        .unwrap_or(raw);
    u32::try_from(damage).is_ok_and(|damage| {
        take_life(
            states,
            runtime,
            (actor, session),
            harm.element,
            damage,
            now_us,
        )
    })
}

/// Takes exactly this life from one player, past every protection.
pub(in crate::gameplay_transport) fn take_life(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    (actor, session): (ExactActorRef, GameSessionId),
    element: HarmElement,
    damage: u32,
    now_us: u64,
) -> bool {
    states
        .apply_creature_damage_kind(
            runtime,
            actor,
            session,
            damage,
            kinds(element).1,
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
        if hazard
            .armed_by
            .is_some_and(|arming| !armed(map, runtime, arming))
        {
            continue;
        }
        if let Some(harm) = hazard.harm_for(vocation)
            && hurt(
                states,
                runtime,
                (actor, session),
                harm,
                &occurrence,
                movement,
            )
        {
            struck = true;
            if let Some(effect) = harm.effect {
                map.facts.emit_movement_effect(at, effect);
            }
        }
        if let Some(poison) = &hazard.poison {
            struck |= infect(
                states,
                runtime,
                (actor, session),
                poison,
                (&occurrence, movement),
            );
            if let Some(effect) = poison.effect {
                map.facts.emit_movement_effect(at, effect);
            }
        }
        if let Some(outfit) = &hazard.outfit
            && dress(states, runtime, (actor, session), outfit, movement)
        {
            struck = true;
            if let Some(effect) = outfit.effect {
                map.facts.emit_movement_effect(at, effect);
            }
        }
        for position in hazard.leaves.iter().flat_map(|leaves| &leaves.positions) {
            let left = hazard.leaves.as_ref().map_or(0, |leaves| leaves.appearance);
            struck |= map
                .facts
                .create_movement_item(tile(*position), left, 0, || true);
        }
    }
    struck
}

/// Gives one player another look for a while, as a costume does; an earlier look is replaced.
fn dress(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    (actor, session): (ExactActorRef, GameSessionId),
    outfit: &StepOutfit,
    now_us: u64,
) -> bool {
    if states.is_dead(actor) {
        return false;
    }
    let next = states.get(runtime, actor, session).and_then(|state| {
        crate::spell::actor_conditions::stage_item_costume(
            state,
            outfit.look_type.into(),
            outfit.duration_ms,
            now_us / 1_000,
        )
        .ok()
    });
    next.is_some_and(|next| states.commit(runtime, actor, session, next))
}

/// Counts the ground, the objects and the creatures of the arming tile. Items that a player
/// dropped there are not map objects and do not count.
fn armed(map: &BundleMap, runtime: &ChannelRuntimeV1, arming: StepArming) -> bool {
    let at = local(arming.position);
    let Some(objects) = tile_entries(map, at).map(|tile| tile.entries.len()) else {
        return false;
    };
    let creatures = runtime.positioned_actors_near(at, 0).map_or(0, |near| {
        near.iter()
            .filter(|(_, position, _)| position.position() == at)
            .count()
    });
    objects + creatures == usize::from(arming.things)
}

/// Poisons one player as the donor's delayed condition does; a running poison is replaced.
fn infect(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    (actor, session): (ExactActorRef, GameSessionId),
    poison: &StepPoison,
    (occurrence, now_us): (&[u8], u64),
) -> bool {
    if states.is_dead(actor) {
        return false;
    }
    let Some(definition) = ConditionDefinition::new_damage_schedule(
        "environment.step_poison",
        1,
        DotElement::Poison,
        DamageSchedule::Decreasing {
            delayed: true,
            minimum: poison.minimum,
            maximum: poison.maximum,
            initial: Some(poison.initial),
            interval_ms: poison.interval_ms,
        },
    ) else {
        return false;
    };
    let Some(current) = states.get(runtime, actor, session) else {
        return false;
    };
    let digest = Sha256::new()
        .chain_update(b"oteryn:step-poison:v1")
        .chain_update(session.as_bytes())
        .chain_update(occurrence)
        .finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let facts = ApplicationFacts {
        now: now_us,
        base_speed: 1,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes(bytes),
    };
    let mut next = current.clone();
    let mut conditions = current.owned_conditions().clone();
    conditions
        .apply_forced_self_damage_schedule(&definition, &facts)
        .is_ok()
        && next
            .apply_batch_conditions(current.owned_conditions(), &conditions)
            .is_ok()
        && next.advance_batch_revision().is_ok()
        && states.commit(runtime, actor, session, next)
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
    use oteryn_gameplay_domain::domain::condition::ConflictKey;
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

    /// Crystal movements_enter_thalas_poison_tile.lua:1-7: fifty falling ticks, six seconds
    /// apart, and no direct hit. trap_in_the_tree.lua:14: a wrong thing count springs nothing.
    #[test]
    fn a_poison_tile_only_poisons_and_a_disarmed_trap_is_harmless() -> TestResult<()> {
        let world = door_world()?;
        let mut world_id = [1; 16];
        (world_id[6], world_id[8]) = (0x70, 0x80);
        let room = crate::content::qualify_native_entry_room(WorldId::decode(&world_id)?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            return Err("bundle cells".into());
        };
        let (runtime, actor, session) = runtime_with_player(0x75);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                FACTS,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .ok_or("player")?;
        let read = |states: &ChannelSpellStates| -> TestResult<_> {
            let state = states.get(&runtime, actor, session).ok_or("player")?;
            let poison = state
                .owned_conditions()
                .get(ConflictKey::Element(DotElement::Poison))
                .map(|poison| poison.definition().key().to_owned());
            Ok((state.health, poison))
        };
        let before = read(&states)?;
        let at = TilePos {
            x: 1,
            y: 1,
            floor: -7,
        };
        let mut step = |hazard: serde_json::Value, movement| -> TestResult<bool> {
            let hazard = serde_json::from_value::<StepHazard>(hazard)?;
            Ok(strike(
                &mut states,
                index.map(),
                &runtime,
                (actor, session),
                at,
                &[&hazard],
                movement,
            ))
        };
        // No tile of this map holds two hundred things.
        assert!(!step(
            serde_json::json!({
                "key": "oteryn:step-hazard/tree", "appearance": 1,
                "harm": {"element": "earth", "minimum": 20, "maximum": 20},
                "armed_by": {"position": {"x": 1, "y": 1, "floor": -7}, "things": 200},
                "sources": ["fixture"]
            }),
            1_000,
        )?);
        assert!(step(
            serde_json::json!({
                "key": "oteryn:step-hazard/thalas", "appearance": 1,
                "poison": {"minimum": 20, "maximum": 70, "initial": 50, "interval_ms": 6000},
                "sources": ["fixture"]
            }),
            1_001,
        )?);
        let after = read(&states)?;
        assert_eq!(before.1, None);
        assert_eq!(after, (before.0, Some("environment.step_poison".into())));
        Ok(())
    }

    /// Crystal movements_mazzinor.lua:1-15: look 1065 for thirty seconds and no hit.
    #[test]
    fn a_vortex_changes_the_look_for_its_time() -> TestResult<()> {
        let world = door_world()?;
        let mut world_id = [1; 16];
        (world_id[6], world_id[8]) = (0x70, 0x80);
        let room = crate::content::qualify_native_entry_room(WorldId::decode(&world_id)?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            return Err("bundle cells".into());
        };
        let (runtime, actor, session) = runtime_with_player(0x76);
        let mut states = ChannelSpellStates::default();
        let health = states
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
        let vortex = serde_json::from_value::<StepHazard>(serde_json::json!({
            "key": "oteryn:step-hazard/vortex", "appearance": 28673,
            "outfit": {"look_type": 1065, "duration_ms": 30_000, "effect": 12},
            "sources": ["fixture"]
        }))?;
        let at = TilePos {
            x: 1,
            y: 1,
            floor: -7,
        };
        let player = (actor, session);
        assert!(strike(
            &mut states,
            index.map(),
            &runtime,
            player,
            at,
            &[&vortex],
            1_000_000,
        ));
        let after = states.get(&runtime, actor, session).ok_or("player")?;
        assert_eq!(after.health, health);
        let look = |now| after.owned_conditions().outfit_at(now);
        assert_eq!(look(1_000_000), Some(1065));
        assert_eq!(look(30_999_999), Some(1065));
        assert_eq!(look(31_000_000), None);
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
