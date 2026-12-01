//! Select the physical recipient and publish only to that exact player after commit.
use super::*;
use crate::durability::{
    DurabilityError,
    item_loop_move::{GroundAddReceipt, GroundAddTarget, LoopMoveReceipt},
};
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use oteryn_gameplay_quests::quest::world_callbacks::{Position, ground_add};

#[derive(Clone, Copy, Debug)]
struct Recipient {
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    at: MovementPositionSnapshot,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PendingArrival {
    recipient: Recipient,
    character: crate::domain::CharacterId,
    rule: &'static ground_add::GroundAdd,
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    map: [u8; 32],
    reset: u64,
}

fn local(position: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(position.x),
        y: i32::from(position.y),
        floor: -i16::from(position.floor),
    }
}

fn tile(position: Position) -> TilePos {
    TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

pub(super) async fn commit(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    command: CommandRef,
    weights: &impl crate::durability::item_loop_move::ItemLoopContent,
    request: &LoopMoveRequest,
    to: WorldTilePosition,
) -> Option<Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>> {
    let rule = ground_add::at(Position {
        x: to.x.try_into().ok()?,
        y: to.y.try_into().ok()?,
        floor: to.floor.try_into().ok()?,
    })?;
    let map = admission.bundle_map()?;
    let key = view::placement_key(tile(rule.anchor), rule.ordinal)?;
    let base = map
        .overlay
        .base()
        .tile(rule.anchor.x, rule.anchor.y, rule.anchor.floor)?;
    let id = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(rule.ordinal))
        .map(|(id, _)| *id)?;
    if !map
        .facts
        .quest_callback_native_object(key, id, rule.appearance)
    {
        return None;
    }

    let prior = match admission
        .root
        .read_item_loop_move_receipt(admission.character, fence.character_id, command)
        .await
    {
        Ok((replay, _)) => replay,
        Err(error) => return Some(Err(error)),
    };
    let occupant = {
        let runtime = admission.runtime.lock().await;
        runtime
            .current_top_actor_on_cell(local(rule.recipient))
            .ok()
            .flatten()
            .and_then(|actor| {
                let (session, lease) = runtime.present_player_lease(actor).ok()?;
                let at = runtime.read_actor_position(actor).ok()?;
                Some((Recipient { actor, session, at }, lease))
            })
    };
    let mut recipient = None;
    let mut slot = None;
    let mut recipient_unavailable = false;
    if let Some((occupant, lease)) = occupant {
        let durable = match admission
            .current_quest_fence_durable(occupant.session)
            .await
        {
            Ok(durable) => durable,
            Err(_) => {
                recipient_unavailable = true;
                None
            }
        };
        if let (Some(durable), Some(catalogue)) = (durable, admission.quest_catalogue.as_deref())
            && durable.character_id.as_bytes() == lease.character_id().as_bytes()
            && durable.character_lease_generation == lease.generation()
        {
            slot = admission
                .revision_sequencer
                .try_acquire(durable.character_id);
            if slot.is_none() {
                recipient_unavailable = true;
            } else {
                let runtime = admission.runtime.lock().await;
                let states = admission.states.spell_states.lock().await;
                if runtime.current_top_actor_on_cell(local(rule.recipient))
                    == Ok(Some(occupant.actor))
                    && runtime.bound_attacker_lease(occupant.actor, occupant.session) == Ok(lease)
                    && admission
                        .states
                        .player_trades
                        .physical(occupant.session, None)
                    && qualifies(admission, &runtime, &states, map, rule, occupant)
                {
                    recipient = Some((occupant, durable, catalogue));
                } else {
                    recipient_unavailable = true;
                }
            }
        } else {
            recipient_unavailable = true;
        }
    }

    if prior == LoopMoveReplay::Absent
        && let Some((recipient, durable, _)) = &recipient
    {
        let Ok(mut arrivals) = admission.states.loop_ground.arrivals.lock() else {
            return Some(Err(DurabilityError::Unavailable));
        };
        // An absent receipt proves any retained attempt rolled back after taking the command lock.
        arrivals.remove(&command);
        if arrivals.len() >= 64 {
            return Some(Err(DurabilityError::Unavailable));
        }
        arrivals.insert(
            command,
            PendingArrival {
                recipient: *recipient,
                character: durable.character_id,
                rule,
                scope: (durable.runtime_scope, durable.scope_ownership_generation),
                map: map.overlay.base().digest(),
                reset: admission.reset_epoch,
            },
        );
    }

    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let check = || -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async {
            let Some((occupant, _, _)) = recipient else {
                return false;
            };
            let runtime = admission.runtime.lock().await;
            let states = admission.states.spell_states.lock().await;
            qualifies(admission, &runtime, &states, map, rule, occupant)
        })
    };
    let result = admission
        .root
        .commit_item_loop_ground_add(
            permit,
            admission.character,
            admission.holder,
            fence,
            command,
            weights,
            request.clone(),
            GroundAddTarget {
                anchor: rule.anchor,
                placement,
                reset_epoch: admission.reset_epoch.try_into().ok()?,
                recipient_unavailable,
                recipient: recipient
                    .as_ref()
                    .map(|(_, fence, catalogue)| (*fence, *catalogue)),
            },
            &check,
        )
        .await;
    if let Some(slot) = &mut slot
        && (result.is_err() || matches!(result, Ok(Ok(GroundAddReceipt { deliver: true, .. }))))
    {
        slot.observe_ground_add();
    }
    match result {
        Ok(Ok(receipt)) => {
            let published = if receipt.moved.replayed {
                reconcile(
                    admission,
                    fence.character_id,
                    command,
                    LoopMoveReplay::Moved,
                )
                .await
            } else if receipt.deliver {
                publish_pending(admission, command).await
            } else {
                forget(admission, command)
            };
            Some(if published {
                Ok(Ok(receipt.moved))
            } else {
                Err(DurabilityError::CommitOutcomeUnknown)
            })
        }
        Ok(Err(refusal)) => {
            forget(admission, command);
            Some(Ok(Err(refusal)))
        }
        Err(error) => Some(Err(error)),
    }
}

fn qualifies(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &crate::foundation::ChannelRuntimeV1,
    states: &super::super::actor_spell::ChannelSpellStates,
    map: &crate::map::boot::BundleMap,
    rule: &ground_add::GroundAdd,
    recipient: Recipient,
) -> bool {
    let Recipient { actor, session, at } = recipient;
    let closed = crate::map::floor::BundleDoors(&map.facts);
    let blocked = super::super::pvp_live::pz_blocked(states, actor, session, admission.owner_now());
    runtime.current_top_actor_on_cell(local(rule.recipient)) == Ok(Some(actor))
        && !states.is_dead(actor)
        && !admission.states.player_trades.transitioning(session)
        && states.spell_idle(runtime, actor, session)
        && crate::map::floor::prepare_quest_callback_teleport(
            runtime,
            admission.movement_cells(),
            actor,
            session,
            at,
            local(rule.destination),
            blocked,
            &closed,
        )
        .is_ok()
}

impl super::LoopGroundCache {
    pub(in crate::gameplay_transport) fn has_pending_arrival(
        &self,
        session: crate::foundation::GameSessionId,
    ) -> bool {
        self.arrivals.lock().map_or(true, |arrivals| {
            arrivals
                .values()
                .any(|arrival| arrival.recipient.session == session)
        })
    }
}

fn pending(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
) -> Result<Option<PendingArrival>, ()> {
    let arrivals = admission
        .states
        .loop_ground
        .arrivals
        .lock()
        .map_err(|_| ())?;
    Ok(arrivals.get(&command).copied())
}

fn forget(admission: &ComposedFreshAdmission<'_, '_, '_>, command: CommandRef) -> bool {
    let Ok(mut arrivals) = admission.states.loop_ground.arrivals.lock() else {
        return false;
    };
    arrivals.remove(&command);
    true
}

pub(super) async fn reconcile(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    mover: crate::domain::CharacterId,
    command: CommandRef,
    replay: LoopMoveReplay,
) -> bool {
    let arrival = match pending(admission, command) {
        Ok(Some(arrival)) => arrival,
        Ok(None) => return true,
        Err(()) => return false,
    };
    if replay != LoopMoveReplay::Moved {
        return forget(admission, command);
    }
    match admission
        .root
        .read_item_loop_ground_add_recipient(admission.character, mover, command, arrival.character)
        .await
    {
        Ok(true) => publish_pending(admission, command).await,
        Ok(false) => forget(admission, command),
        Err(_) => false,
    }
}

async fn publish_pending(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
) -> bool {
    let mut runtime = admission.runtime.lock().await;
    let mut states = admission.states.spell_states.lock().await;
    let Ok(arrival) = pending(admission, command) else {
        return false;
    };
    let Some(PendingArrival {
        recipient: Recipient { actor, session, .. },
        character,
        rule,
        scope,
        map,
        reset,
        ..
    }) = arrival
    else {
        return true;
    };
    let Some(world) = admission
        .bundle_map()
        .filter(|world| world.overlay.base().digest() == map)
    else {
        return false;
    };
    if runtime.encounter_owner_scope() != scope
        || admission.reset_epoch != reset
        || !runtime
            .present_player_lease(actor)
            .is_ok_and(|(current, lease)| {
                current == session && lease.character_id().as_bytes() == character.as_bytes()
            })
    {
        return false;
    }
    let Ok(at) = runtime.read_actor_position(actor) else {
        return false;
    };
    let closed = crate::map::floor::BundleDoors(&world.facts);
    let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
        &runtime,
        admission.movement_cells(),
        actor,
        session,
        at,
        local(rule.destination),
        &closed,
    ) else {
        return false;
    };
    if !admission.states.player_trades.physical(session, None) {
        return false;
    }
    let Ok(arrivals) = runtime.commit_quest_relocation(vec![proof], || true) else {
        return false;
    };
    let Some(arrival) = arrivals.first() else {
        return false;
    };
    world
        .facts
        .emit_movement_effect(tile(rule.destination), rule.arrival_effect);
    states.stage_special_movement_step(
        &runtime,
        world,
        actor,
        session,
        admission.owner_now().get(),
        Some(at.position()),
        arrival.position(),
        None,
    );
    forget(admission, command)
}
