//! Select the physical recipient and publish only to that exact player after commit.
use super::*;
use crate::durability::{
    DurabilityError,
    item_loop_move::{GroundAddReceipt, GroundAddRecipient, GroundAddTarget, LoopMoveReceipt},
};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, MovementPositionSnapshot};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, ground_add};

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

pub(super) async fn reconcile(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    mover: crate::durability::item_transfer::CurrentCharacterItemFence,
    command: CommandRef,
) -> bool {
    let Ok(delivery) = admission
        .root
        .read_ground_add_delivery(admission.character, mover, command)
        .await
    else {
        return false;
    };
    let Some(delivery) = delivery else {
        return true;
    };
    let Some(map) = admission.bundle_map() else {
        return false;
    };
    let Some(rule) = ground_add::rules()
        .ok()
        .and_then(|rules| rules.iter().find(|rule| rule.key == delivery.transition))
    else {
        return false;
    };
    let Some(key) = view::placement_key(tile(rule.anchor), rule.ordinal) else {
        return false;
    };
    if delivery.epoch != admission.reset_epoch
        || delivery.placement.get(..32) != Some(map.overlay.base().digest().as_slice())
        || delivery.placement.get(32..) != Some(key.to_be_bytes().as_slice())
    {
        return true;
    }
    let Some(_permit) = admission.spell_lane_permit().await else {
        return false;
    };
    let occupant = {
        let runtime = admission.runtime.lock().await;
        runtime
            .positioned_player_for_session(delivery.session)
            .ok()
            .flatten()
    };
    let Some((actor, at)) = occupant.filter(|(actor, at)| {
        actor.placement_identity() == delivery.actor
            && at.revision() == delivery.movement_revision
            && at.position() == local(rule.recipient)
    }) else {
        // The original live position no longer needs delivery. Fresh admission
        // uses the destination saved in the retirement transaction.
        return true;
    };
    let Ok(recipient) = admission
        .current_quest_fence_durable(delivery.session)
        .await
    else {
        return false;
    };
    if let Some(fence) = recipient.filter(|fence| {
        fence.character_id == delivery.character
            && fence.character_lease_generation == delivery.lease
            && fence.runtime_scope == mover.runtime_scope
            && fence.scope_ownership_generation == mover.scope_ownership_generation
    }) {
        let occupant = Recipient {
            actor,
            at,
            session: delivery.session,
        };
        publish(admission, map, rule, occupant, fence, delivery.frame).await;
    }
    true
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

    let closed = crate::map::floor::BundleDoors(&map.facts);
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
                if runtime.bound_attacker_lease(occupant.actor, occupant.session) == Ok(lease)
                    && let Some(proof) =
                        prepare(admission, rule, &occupant, &runtime, &states, &closed)
                    && let Some(arrival) =
                        admission.paid_arrival(&runtime, &states, occupant.session, &proof)
                {
                    let target = GroundAddRecipient {
                        fence: durable,
                        catalogue,
                        arrival,
                        actor: occupant.actor.placement_identity(),
                        movement_revision: occupant.at.revision(),
                    };
                    recipient = Some((occupant, target));
                } else {
                    recipient_unavailable = true;
                }
            }
        }
    }

    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let commit = |target| {
        admission.root.commit_item_loop_ground_add(
            permit,
            admission.character,
            admission.holder,
            fence,
            command,
            weights,
            request.clone(),
            target,
        )
    };
    let reset_epoch = admission.reset_epoch.try_into().ok()?;
    let target = || GroundAddTarget {
        anchor: rule.anchor,
        placement: placement.clone(),
        reset_epoch,
        frame,
        recipient_unavailable,
        recipient: recipient.as_ref().map(|(_, target)| target.clone()),
    };
    let budget = super::super::AdmissionRetryBudget::for_command(admission.root);
    let result = budget
        .retry_durability("coal_basin_move", || commit(target()))
        .await;
    let result = if matches!(result, Err(DurabilityError::CommitOutcomeUnknown)) {
        budget
            .retry_durability("coal_basin_replay", || commit(target()))
            .await
    } else {
        result
    };
    if let Some(slot) = &mut slot
        && (result.is_err() || matches!(result, Ok(Ok(GroundAddReceipt { deliver: true, .. }))))
    {
        slot.observe_ground_add();
    }
    match result {
        Ok(Ok(receipt)) => {
            if receipt.deliver
                && let Some((occupant, target)) = recipient
            {
                publish(admission, map, rule, occupant, target.fence, frame).await;
            }
            Some(Ok(Ok(receipt.moved)))
        }
        Ok(Err(refusal)) => Some(Ok(Err(refusal))),
        Err(error) => Some(Err(error)),
    }
}

async fn publish(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    map: &crate::map::boot::BundleMap,
    rule: &ground_add::GroundAdd,
    Recipient { actor, session, at }: Recipient,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    frame: [u8; 32],
) {
    let mut runtime = admission.runtime.lock().await;
    let mut states = admission.states.spell_states.lock().await;
    if runtime.binding().scope_generation() != fence.scope_ownership_generation
        || runtime.content_pin().frame_binding_digest() != frame
        || !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
    {
        return;
    }
    let recipient = Recipient { actor, session, at };
    let closed = crate::map::floor::BundleDoors(&map.facts);
    let Some(proof) = prepare(admission, rule, &recipient, &runtime, &states, &closed) else {
        return;
    };
    if let Ok(arrival) = runtime.commit_source_step(proof) {
        map.facts
            .emit_movement_effect(tile(rule.destination), rule.arrival_effect);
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
    }
}

fn prepare<'a>(
    admission: &'a ComposedFreshAdmission<'_, '_, '_>,
    rule: &ground_add::GroundAdd,
    &Recipient { actor, session, at }: &Recipient,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    closed: &'a dyn crate::map::floor::CellBlocker,
) -> Option<impl crate::foundation::SourceStepCommitProof + 'a> {
    if runtime.current_top_actor_on_cell(local(rule.recipient)) != Ok(Some(actor))
        || states.is_dead(actor)
        || !states.spell_idle(runtime, actor, session)
        || !admission.states.player_trades.physical(session, None)
    {
        return None;
    }
    let blocked = super::super::pvp_live::pz_blocked(states, actor, session, admission.owner_now());
    crate::map::floor::prepare_quest_callback_teleport(
        runtime,
        &admission.movement_cells,
        actor,
        session,
        at,
        local(rule.destination),
        blocked,
        closed,
    )
    .ok()
}
