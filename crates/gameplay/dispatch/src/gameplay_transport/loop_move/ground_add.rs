//! Select the physical recipient and publish only to that exact player after commit.
use super::*;
use crate::durability::{
    DurabilityError,
    item_loop_move::{GroundAddDelivery, GroundAddRecipient, GroundAddTarget, LoopMoveReceipt},
};
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use oteryn_gameplay_quests::quest::world_callbacks::{Position, ground_add};

#[derive(Clone, Copy)]
struct Recipient {
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    at: MovementPositionSnapshot,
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

    let (occupant, frame) = {
        let runtime = admission.runtime.lock().await;
        let occupant = runtime
            .current_top_actor_on_cell(local(rule.recipient))
            .ok()
            .flatten()
            .and_then(|actor| {
                let (session, lease) = runtime.present_player_lease(actor).ok()?;
                let at = runtime.read_actor_position(actor).ok()?;
                Some((Recipient { actor, session, at }, lease))
            });
        (occupant, runtime.content_pin().frame_binding_digest())
    };
    let recipient_selected = occupant.is_some();
    let mut recipient = None;
    let mut selected_occupant = None;
    let mut slot = None;
    if let Some((occupant, lease)) = occupant {
        let durable = admission
            .current_quest_fence_durable(occupant.session)
            .await;
        if let (Ok(Some(durable)), Some(catalogue)) =
            (durable, admission.quest_catalogue.as_deref())
            && durable.character_id.as_bytes() == lease.character_id().as_bytes()
            && durable.character_lease_generation == lease.generation()
        {
            slot = admission
                .revision_sequencer
                .try_acquire(durable.character_id);
            if slot.is_some() {
                let runtime = admission.runtime.lock().await;
                let states = admission.states.spell_states.lock().await;
                if runtime.current_top_actor_on_cell(local(rule.recipient))
                    == Ok(Some(occupant.actor))
                    && runtime.read_actor_position(occupant.actor) == Ok(occupant.at)
                    && runtime.bound_attacker_lease(occupant.actor, occupant.session) == Ok(lease)
                    && let Ok(proof) = prepare(
                        admission,
                        map,
                        &runtime,
                        &states,
                        &occupant,
                        rule.destination,
                    )
                    && let Some(arrival) =
                        admission.paid_arrival(&runtime, &states, occupant.session, &proof)
                {
                    let arrivals = &admission.states.quest_callbacks.ground_arrivals;
                    if arrivals.lock().is_ok_and(|mut pending| {
                        pending
                            .entry(occupant.session)
                            .or_insert((command, occupant.at.revision()))
                            .0
                            == command
                    }) {
                        selected_occupant = Some((occupant, lease));
                        recipient = Some(GroundAddRecipient {
                            fence: durable,
                            catalogue,
                            arrival,
                            movement_revision: occupant.at.revision(),
                            actor_placement: occupant.actor.placement_identity(),
                        });
                    }
                }
            }
        }
    }

    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let check: &crate::durability::item_loop_move::GroundMoveCommitCheck<'_> = &|| {
        Box::pin(async {
            let Some((occupant, lease)) = selected_occupant else {
                return false;
            };
            let runtime = admission.runtime.lock().await;
            let states = admission.states.spell_states.lock().await;
            runtime.current_top_actor_on_cell(local(rule.recipient)) == Ok(Some(occupant.actor))
                && runtime.read_actor_position(occupant.actor) == Ok(occupant.at)
                && runtime.bound_attacker_lease(occupant.actor, occupant.session) == Ok(lease)
                && runtime.content_pin().frame_binding_digest() == frame
                && prepare(
                    admission,
                    map,
                    &runtime,
                    &states,
                    &occupant,
                    rule.destination,
                )
                .is_ok()
        })
    };
    let reset_epoch = admission.reset_epoch.try_into().ok()?;
    let commit = || {
        admission.root.commit_item_loop_ground_add(
            permit,
            admission.character,
            admission.holder,
            fence,
            command,
            weights,
            request.clone(),
            GroundAddTarget {
                anchor: rule.anchor,
                placement: placement.clone(),
                reset_epoch,
                frame,
                recipient_unavailable: recipient_selected && recipient.is_none(),
                recipient: recipient.clone(),
            },
            check,
        )
    };
    let budget = super::super::AdmissionRetryBudget::for_command(admission.root);
    let result = budget.retry_durability("coal_basin_move", commit).await;
    let result = if matches!(result, Err(DurabilityError::CommitOutcomeUnknown)) {
        budget.retry_durability("coal_basin_replay", commit).await
    } else {
        result
    };
    if let Some(slot) = &mut slot
        && (result.is_err() || matches!(&result, Ok(Ok(receipt)) if receipt.delivery.is_some()))
    {
        slot.observe_ground_add();
    }
    match result {
        Ok(Ok(receipt)) => {
            if let Some(delivery) = receipt.delivery {
                #[cfg(test)]
                if admission
                    .states
                    .quest_callbacks
                    .interrupt_after_commit
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    return Some(Err(DurabilityError::Unavailable));
                }
                if !publish(admission, map, command, delivery).await {
                    return Some(Err(DurabilityError::CommitOutcomeUnknown));
                }
            } else {
                release(admission, command);
            }
            Some(Ok(Ok(receipt.moved)))
        }
        Ok(Err(refusal)) => {
            release(admission, command);
            Some(Ok(Err(refusal)))
        }
        Err(error) => Some(Err(error)),
    }
}

pub(super) async fn reconcile(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
    delivery: Option<GroundAddDelivery>,
) -> bool {
    match (admission.bundle_map(), delivery) {
        (Some(map), Some(delivery)) if map.overlay.base().digest() == delivery.bundle => {
            publish(admission, map, command, delivery).await
        }
        _ => {
            release(admission, command);
            true
        }
    }
}

pub(super) fn release(admission: &ComposedFreshAdmission<'_, '_, '_>, command: CommandRef) {
    if let Ok(mut pending) = admission.states.quest_callbacks.ground_arrivals.lock() {
        pending.retain(|_, (held, _)| *held != command);
    }
}

fn prepare<'a>(
    admission: &'a ComposedFreshAdmission<'_, '_, '_>,
    map: &'a crate::map::boot::BundleMap,
    runtime: &crate::foundation::ChannelRuntimeV1,
    states: &crate::gameplay_transport::actor_spell::ChannelSpellStates,
    recipient: &Recipient,
    destination: Position,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, ()> {
    let Recipient { actor, session, at } = *recipient;
    if states.is_dead(actor)
        || !states.spell_idle(runtime, actor, session)
        || !admission.states.player_trades.physical(session, None)
    {
        return Err(());
    }
    let blocked = super::super::pvp_live::pz_blocked(states, actor, session, admission.owner_now());
    crate::map::floor::prepare_quest_callback_teleport(
        runtime,
        &admission.movement_cells,
        actor,
        session,
        at,
        local(destination),
        blocked,
        &map.facts,
    )
    .map_err(|_| ())
}

async fn publish(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    map: &crate::map::boot::BundleMap,
    command: CommandRef,
    delivery: GroundAddDelivery,
) -> bool {
    let mut runtime = admission.runtime.lock().await;
    let mut states = admission.states.spell_states.lock().await;
    if delivery.reset_epoch != admission.reset_epoch
        || delivery.frame != runtime.content_pin().frame_binding_digest()
    {
        release(admission, command);
        return true;
    }
    let Ok(actors) = runtime.positioned_actor_census() else {
        return false;
    };
    let Some((actor, at, _)) = actors.into_iter().find(|(actor, _, session)| {
        *session == Some(delivery.session)
            && actor.placement_identity() == delivery.actor_placement
            && runtime
                .present_player_lease(*actor)
                .is_ok_and(|(_, lease)| {
                    lease.character_id().as_bytes() == delivery.character.as_bytes()
                        && lease.generation() == delivery.lease
                })
    }) else {
        // The durable destination is already the recipient's next entry position.
        release(admission, command);
        return true;
    };
    let session = delivery.session;
    // A live reservation also covers movement while PostgreSQL was waiting.
    // Once it is released, a replay cannot act on a later movement revision.
    let held = admission
        .states
        .quest_callbacks
        .ground_arrivals
        .lock()
        .is_ok_and(|pending| pending.get(&session) == Some(&(command, delivery.movement_revision)));
    if (!held && at.revision() != delivery.movement_revision)
        || at.position() == local(delivery.destination)
    {
        release(admission, command);
        return true;
    }
    let Ok(proof) = prepare(
        admission,
        map,
        &runtime,
        &states,
        &Recipient { actor, session, at },
        delivery.destination,
    ) else {
        return false;
    };
    let Ok(arrival) = runtime.commit_source_step(proof) else {
        return false;
    };
    map.facts
        .emit_movement_effect(tile(delivery.destination), delivery.arrival_effect);
    states.stage_special_movement_step(
        &runtime,
        map,
        actor,
        session,
        admission.owner_now().get(),
        Some(at.position()),
        arrival.position(),
        None,
    );
    release(admission, command);
    true
}
