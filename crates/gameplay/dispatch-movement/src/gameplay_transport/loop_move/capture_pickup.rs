//! Pickup of exact creature captures published by the movement map owner.
use super::*;
use crate::durability::{
    quest_state::capture_pickup::{CapturePickupOutcome, CapturePickupSource},
    reward_claim_mint::QuestRewardAdmission,
    spell_owner_commit::SpellLanePermit,
};
use crate::map::facts::CapturedMovementItem;

fn source(capture: CapturedMovementItem, reset_epoch: u64) -> CapturePickupSource {
    CapturePickupSource::new(capture.creature, reset_epoch)
}

pub(super) async fn reconcile(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    claim: &str,
) -> bool {
    let (Some(map), Some(key)) = (
        admission.host.bundle_map(),
        CapturePickupSource::entry_key(claim),
    ) else {
        return true;
    };
    // Publish only while holding the same lane as pickup and map views.
    let Some(_permit) = admission.host.optional_spell_lane_permit().await else {
        return false;
    };
    let Some(capture) = map
        .facts
        .captured_movement_item(key)
        .filter(|capture| source(*capture, admission.reset_epoch).claim_key() == claim)
    else {
        return true;
    };
    if !map
        .facts
        .remove_movement_item(capture.position, key, capture.appearance)
    {
        return false;
    }
    admission
        .states
        .browse_fields
        .committed_move(ItemKey::MapAdded(key), None);
    admission.states.loop_ground.invalidate();
    true
}

pub(super) async fn pickup(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    permit: &SpellLanePermit,
    key: u64,
) -> LoopMoveResult {
    let refused = LoopMoveResult::Refused;
    let Some(map) = admission.host.bundle_map() else {
        return refused(LoopMoveRefusal::NotSupported);
    };
    let Some(capture) = map.facts.captured_movement_item(key) else {
        return refused(LoopMoveRefusal::NotSupported);
    };
    // The existing claim MINT appends to the main backpack (view slot zero).
    if request.target != LoopTarget::MainBackpack
        || request.slot.is_some_and(|slot| slot != 0)
        || request.count.is_some_and(|count| count != 1)
    {
        return refused(LoopMoveRefusal::NotSupported);
    }
    let Some(fence) = command.item_fence else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let mut slot = admission
        .revision_sequencer
        .acquire(fence.character_id)
        .await;
    let native = {
        let mut runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        let Some(native) = native_for_move(
            &runtime,
            admission.active_generation,
            states.is_dead(actor),
            !states.spell_idle(&runtime, actor, command.game_session_id),
        ) else {
            return refused(LoopMoveRefusal::Rejected);
        };
        if capture.creature.actor().runtime_scope() != fence.runtime_scope
            || capture.creature.actor().scope_generation() != fence.scope_ownership_generation
            || !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        {
            return refused(LoopMoveRefusal::Rejected);
        }
        let Some(at) = super::super::bundle_map_position::bundle_map_position(
            &mut runtime,
            &admission.movement_cells,
            actor,
        ) else {
            return refused(LoopMoveRefusal::Stale);
        };
        if !in_reach(
            (at.at.x, at.at.y, at.at.floor),
            (
                i32::from(capture.position.x),
                i32::from(capture.position.y),
                i16::from(capture.position.floor),
            ),
        ) {
            return LoopMoveResult::TooFar;
        }
        native
    };
    let Some(catalogue) = &admission.quest_catalogue else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let weights = NativeItemWeights(native).for_pickup(&admission.0, command.game_session_id);
    let reward = QuestRewardAdmission {
        selected_fish: None,
        native,
        weights: &weights,
        fee_payment: None,
        actor_conditions: None,
        carried_use: None,
        creature_use: None,
        peer_use: None,
    };
    let command = CommandRef::new(command.game_session_id, command_id);
    let pickup = admission
        .root
        .commit_capture_pickup(
            permit,
            admission.character,
            admission.holder,
            fence,
            command,
            source(capture, admission.reset_epoch),
            reward,
            catalogue.content_revision(),
        )
        .await;
    if matches!(pickup, Ok(CapturePickupOutcome::Committed) | Err(_)) {
        slot.observe_capture_progress();
    }
    drop(slot);
    match pickup {
        Ok(outcome @ (CapturePickupOutcome::Committed | CapturePickupOutcome::Taken)) => {
            if !map
                .facts
                .remove_movement_item(capture.position, key, capture.appearance)
            {
                return LoopMoveResult::Unknown;
            }
            admission
                .states
                .browse_fields
                .committed_move(request.item, None);
            admission.states.loop_ground.invalidate();
            if outcome == CapturePickupOutcome::Taken {
                return refused(LoopMoveRefusal::Stale);
            }
            LoopMoveResult::Committed
        }
        Ok(CapturePickupOutcome::NoRoom) => refused(LoopMoveRefusal::NoRoom),
        Ok(CapturePickupOutcome::Rejected) => refused(LoopMoveRefusal::Rejected),
        Err(_) => LoopMoveResult::Unknown,
    }
}
