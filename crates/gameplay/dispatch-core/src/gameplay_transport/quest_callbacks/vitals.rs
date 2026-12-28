//! Core part of `gameplay_transport::quest_callbacks::vitals`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::content::ReferenceResistanceKind;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::paced_movement::special_movement::tile_entries;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
use oteryn_gameplay_foundation::foundation::condition::DamageSchedule;
use oteryn_gameplay_quests::quest::step_hazards;
use oteryn_gameplay_quests::quest::step_hazards::StepArming;
use oteryn_gameplay_quests::quest::step_hazards::StepHazard;
use oteryn_gameplay_quests::quest::step_hazards::StepOutfit;
use oteryn_gameplay_quests::quest::step_hazards::StepPoison;
use oteryn_simulation_determinism::DecisionOccurrenceId;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use oteryn_simulation_determinism::deterministic_decision_u64;
use sha2::Digest;
use sha2::Sha256;
use world_callbacks::Harm;
use world_callbacks::HarmElement;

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
pub fn draw(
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
pub fn hurt(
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
pub fn take_life(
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

pub fn strike(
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
