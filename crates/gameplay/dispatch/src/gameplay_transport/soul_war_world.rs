//! Literal Soul War World triggers after the canonical physical STEP commits.
use super::paced_movement::{PendingStepPublication, PendingStepReward as _};
use super::{ComposedFreshAdmission, HolderBusy};
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_world::ENTRANCES;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_world::is_reward_gate_cell;

pub(super) async fn committed_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    step: &mut PendingStepPublication,
) -> Result<(), HolderBusy> {
    if let Some(origin) = step.origin
        && !hunt_entry(owner, origin, step).await?
    {
        raid_entry(owner, origin, step).await;
    }
    Ok(())
}

async fn raid_entry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    origin: MovementPositionSnapshot,
    step: &PendingStepPublication,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_world::raid_entry(
        &owner.quests(),
        origin,
        step,
    )
    .await;
}

/// Hunt entries (Crystal 201189f moveevent-soul_war_entrances.lua:1-49) and the
/// reward gate (Soul War evidence element 296) are independent of boss rooms.
async fn hunt_entry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    origin: MovementPositionSnapshot,
    step: &mut PendingStepPublication,
) -> Result<bool, HolderBusy> {
    enum Entrance {
        Hunt([i32; 3]),
        Reward,
    }

    let (actor, session, committed) = (step.actor, step.session, step.at);
    let Some(room) = owner.rooms().gate_monster_ai() else {
        return Ok(false);
    };
    let Some(active) = owner.active_generation else {
        return Ok(false);
    };
    let runtime = owner.runtime.lock().await;
    let Some(context) = active.qualify_published_world_context(room, runtime.content_pin()) else {
        return Ok(false);
    };
    if !matches!(
        runtime.binding().runtime_scope(),
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) || runtime.read_actor_position(actor) != Ok(committed)
        || runtime.player_control_facts(actor, session).is_err()
    {
        return Ok(false);
    }
    let at = committed.position();
    let frame = context.source_frame();
    let Some(source) = frame.source_position((at.x, at.y, at.floor)) else {
        return Ok(false);
    };
    let entrance = if let Ok(index) = ENTRANCES.hunts.binary_search_by_key(&source, |row| row.0) {
        Entrance::Hunt(ENTRANCES.hunts[index].1)
    } else if source == ENTRANCES.reward_gate && step.translated == committed {
        Entrance::Reward
    } else {
        return Ok(false);
    };
    let reward = matches!(entrance, Entrance::Reward);
    // The relocation rides on the STEP acknowledgement while its receipt is live.
    // A later drain still applies the gate, as an ordinary source step.
    let receipt = reward && {
        let states = owner.states.spell_states.lock().await;
        step.reward_is_current(owner, &states)
    };
    drop(runtime);
    let fence = match owner.current_quest_fence_durable(session).await {
        Ok(Some(fence)) => fence,
        Err(error) if reward => return super::checkout_outcome(&error).map_or(Ok(true), Err),
        _ => return Ok(true),
    };
    if receipt && fence.connection_generation.get() != step.generation {
        return Ok(true);
    }
    let state = match owner
        .root
        .read_soul_war_state(owner.character, owner.holder, fence)
        .await
    {
        Ok(state) => state,
        Err(CharacterProgressionError::Unavailable(error)) if reward => {
            return super::checkout_outcome(&error).map_or(Ok(true), Err);
        }
        Err(_) => return Ok(true),
    };
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    if !context.matches(room, runtime.content_pin())
        || runtime.owner_fence().is_err()
        || runtime.read_actor_position(actor) != Ok(committed)
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        || !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
        || states.is_dead(actor)
    {
        return Ok(true);
    }
    let Some(player) = states.get(&runtime, actor, session) else {
        return Ok(true);
    };
    let (message, destination) = match entrance {
        Entrance::Hunt(destination) => {
            let message = if player.character_facts().level < ENTRANCES.level {
                Some(ENTRANCES.low_level)
            } else if !state.access() {
                Some(ENTRANCES.denied)
            } else {
                None
            };
            (message, message.is_none().then_some(destination))
        }
        Entrance::Reward => {
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
            {
                return Ok(true);
            }
            (None, state.completed().then_some(ENTRANCES.reward_landing))
        }
    };
    let reward_return = reward && destination.is_none();
    let reward_message = ENTRANCES.reward_refusal;
    let destination = if let Some(destination) = destination {
        let Some((x, y, floor)) = frame.physical_position(destination) else {
            return Ok(true);
        };
        MovementLocalPosition { x, y, floor }
    } else {
        origin.position()
    };
    let Some(map) = owner.bundle_map() else {
        return Ok(true);
    };
    let closed = crate::map::floor::BundleDoors(&map.facts);
    if reward_return {
        if let Ok(proof) = crate::map::floor::prepare_quest_step_return(
            &runtime,
            owner.movement_cells(),
            actor,
            session,
            committed,
            origin.position(),
            &closed,
            committed.facing(),
        ) {
            // A receipt that expired meanwhile hands the proof back for an
            // ordinary source step.
            let proof = if receipt {
                step.commit_reward(&owner.movement(), &mut runtime, &states, proof)
            } else {
                Err(proof)
            };
            let returned = match proof {
                Ok(committed) => committed,
                Err(proof) => runtime.commit_source_step(proof).is_ok(),
            };
            if returned {
                owner.states.server_messages.send_current(
                    session,
                    oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(
                        reward_message.into(),
                    ),
                );
            }
        }
        return Ok(true);
    }
    let blocked = super::pvp_live::pz_blocked(&states, actor, session, owner.owner_now());
    let Ok(proof) = crate::map::floor::prepare_scripted_quest_teleport_facing(
        &runtime,
        owner.movement_cells(),
        actor,
        session,
        committed,
        destination,
        blocked,
        &closed,
        committed.facing(),
        !reward,
    ) else {
        return Ok(true);
    };
    let proof = if receipt {
        match step.commit_reward(&owner.movement(), &mut runtime, &states, proof) {
            Ok(_) => return Ok(true),
            Err(proof) => proof,
        }
    } else {
        proof
    };
    if runtime.commit_source_step(proof).is_err() {
        return Ok(true);
    }
    if let Some(message) = message {
        owner.states.server_messages.send_current(
            session,
            oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(message.into()),
        );
    }
    // Convert the current physical frame to the map's negative source floor.
    let effect = |at: crate::foundation::MovementLocalPosition| {
        if let Some([x, y, z]) = frame.source_position((at.x, at.y, at.floor))
            && let Some(z) = z.checked_neg()
            && let (Ok(x), Ok(y), Ok(floor)) = (x.try_into(), y.try_into(), z.try_into())
        {
            map.facts.emit_movement_effect(
                crate::map::overlay::TilePos { x, y, floor },
                ENTRANCES.effect,
            );
        }
    };
    if message.is_none() && !reward {
        effect(origin.position());
    }
    effect(destination);
    Ok(true)
}
