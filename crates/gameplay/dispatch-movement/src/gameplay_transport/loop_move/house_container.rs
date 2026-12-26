//! Named-House containers retain the existing container handles and nested item owner.
//! A carried read grants no House custody; current House roots have their own fenced read.
use super::super::container_view::ContainerObservation;
use super::super::host::{MovementHost, MovementOwner};
use super::super::item_ref_admission::{definition_ref, pinned_index};
use super::super::item_view::{ItemKey, ViewItem};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{CheckoutOutcome, consume_transform::HouseActionContext};
use crate::foundation::{ExactActorRef, RuntimeScopeRefV1};
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use oteryn_protocol_oteryn::container_tree::MAX_CONTAINER_VIEW_ENTRIES;
use std::num::NonZeroU32;

pub(super) async fn observe(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
    house_capacity_v2: bool,
) -> Option<ContainerObservation> {
    let fence = fence?;
    if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }) {
        return None;
    }
    let ItemKey::Instance(container) = target else {
        return Some(ContainerObservation::Gone);
    };
    let _lane = super::super::flag_lane_checkout(
        admission
            .host
            .try_spell_lane_permit()
            .await
            .checkout_outcome(),
    )?;
    let (context, index) = {
        let runtime = admission.runtime.lock().await;
        let context = match HouseActionContext::from_native_owner(
            &runtime,
            actor,
            fence.game_session_id,
            fence,
        ) {
            Ok(context) => context,
            Err(_) => return Some(ContainerObservation::Gone),
        };
        (
            context,
            pinned_index(&runtime, admission.active_generation)?,
        )
    };
    if !admission
        .root
        .house_action_current(admission.holder, &context)
        .await
        .map_err(super::super::flag_checkout)
        .ok()?
    {
        return Some(ContainerObservation::Gone);
    }
    // Preserve carried custody; only the actual same-House owner may supply a
    // separate bounded House graph. Neither path falls through to Channel Ground.
    let carried = admission
        .root
        .read_item_loop_container(admission.character, fence.character_id, container)
        .await
        .map_err(super::super::flag_checkout)
        .ok()?;
    let (read, is_house) = match carried {
        Some(read) => (Some(read), false),
        None => (
            admission
                .root
                .read_house_item_loop_container_with_capacity(
                    admission.character,
                    admission.holder,
                    &context,
                    container,
                    house_capacity_v2,
                )
                .await
                .map_err(super::super::flag_checkout)
                .ok()?,
            true,
        ),
    };
    let Some(read) = read else {
        return Some(ContainerObservation::Gone);
    };
    if !admission
        .root
        .house_action_current(admission.holder, &context)
        .await
        .map_err(super::super::flag_checkout)
        .ok()?
    {
        return Some(ContainerObservation::Gone);
    }
    {
        let runtime = admission.runtime.lock().await;
        if !HouseActionContext::from_native_owner(&runtime, actor, fence.game_session_id, fence)
            .is_ok_and(|current| current.position() == context.position())
            || pinned_index(&runtime, admission.active_generation).is_none()
        {
            return Some(ContainerObservation::Gone);
        }
    }
    let native = admission.active_generation?.native_gameplay()?;
    let limit = if is_house && house_capacity_v2 {
        oteryn_protocol_oteryn::container_tree::MAX_HOUSE_CONTAINER_VIEW_ENTRIES
    } else {
        MAX_CONTAINER_VIEW_ENTRIES
    };
    let capacity = read
        .capacity_override
        .map(u32::from)
        .or_else(|| {
            generation_item_facts(native, &read.container.definition)
                .ok()
                .and_then(|facts| facts.container_capacity)
        })
        .and_then(|capacity| u8::try_from(capacity).ok())
        .filter(|capacity| (1..=limit).contains(&usize::from(*capacity)));
    let Some(capacity) = capacity else {
        return Some(ContainerObservation::NotAContainer);
    };
    if read.entries.len() > usize::from(capacity) {
        return Some(ContainerObservation::Gone);
    }
    let entries = read
        .entries
        .iter()
        .take(usize::from(capacity))
        .map(|entry| {
            Some(ViewItem {
                appearance_id: super::super::item_view::appearance_of(&entry.item.definition),
                key: ItemKey::Instance(entry.item.item_instance_id),
                item_definition_ref: definition_ref(index, &entry.item.definition)?,
                count: NonZeroU32::new(entry.item.quantity)?,
                sub_type: read
                    .fluids
                    .get(&entry.item.item_instance_id)
                    .copied()
                    .map_or(0, u32::from),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ContainerObservation::Container {
        carried: !is_house,
        parent: read.parent.map(ItemKey::Instance),
        capacity,
        entries,
    })
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseMoveCommitFault {
    DelayedResponse,
    LostResponse,
    Rollback,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HOUSE_MOVE_COMMIT_FAULT: HouseMoveCommitFault;
}

#[allow(
    clippy::too_many_arguments,
    reason = "binds the named-House destination and source observation"
)]
pub(super) async fn move_item(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: super::super::connection::UseCommand,
    request: super::super::item_move::LoopMove,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
) -> super::super::item_move::LoopMoveResult {
    use super::super::item_move::{LoopMoveResult, LoopTarget};
    use crate::durability::item_loop_move::{LoopDestination, LoopMoveRefusal, LoopMoveRequest};
    let refused = LoopMoveResult::Refused;
    let Some(fence) = command.item_fence else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let ItemKey::Instance(item) = request.item else {
        return refused(LoopMoveRefusal::NotSupported);
    };
    let (context, native) = {
        let runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        if !runtime
            .house_player_control_facts(actor, command.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return refused(LoopMoveRefusal::Rejected);
        }
        let Some(native) = super::super::host::native_for_move(
            &runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        ) else {
            return refused(LoopMoveRefusal::Rejected);
        };
        let Ok(context) =
            HouseActionContext::from_native_owner(&runtime, actor, command.game_session_id, fence)
        else {
            return refused(LoopMoveRefusal::Rejected);
        };
        (context, native)
    };
    let destination = match request.target {
        LoopTarget::MainBackpack => LoopDestination::MainBackpack,
        LoopTarget::Container(ItemKey::Instance(parent)) => LoopDestination::Container(parent),
        _ => return refused(LoopMoveRefusal::NotSupported),
    };
    let Ok(id) = crate::foundation::CommandId::new(command.command_id) else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let command_ref = crate::foundation::CommandRef::new(command.game_session_id, id);
    admission.host.mark_item_mutation(
        command_ref,
        super::super::session_ingress::ItemMutationReceipt::HouseMove(context.receipt_context()),
    );
    let weights = super::super::item_ref_admission::NativeItemWeights(native)
        .for_pickup(&admission.0, fence.game_session_id);
    let write = admission.root.commit_house_item_loop_drag_at(
        permit,
        admission.character,
        admission.holder,
        &context,
        command_ref,
        &weights,
        LoopMoveRequest {
            item,
            count: request.count,
            pickup_cell: None,
            destination,
        },
        house_capacity_v2,
        // Capability 510: the placed entry takes the requested slot in the same transaction.
        request.slot,
        binding,
        equipped_slot,
    );
    #[cfg(any(test, feature = "test-support"))]
    let write = async {
        match HOUSE_MOVE_COMMIT_FAULT.try_with(|fault| *fault) {
            Ok(HouseMoveCommitFault::DelayedResponse) => {
                let deadline = super::super::item_command_retry_deadline();
                let result = write.await;
                tokio::time::sleep_until(deadline + std::time::Duration::from_millis(50)).await;
                result
            }
            Ok(HouseMoveCommitFault::LostResponse) => {
                crate::durability::with_stalled_commit_response(write)
                    .await
                    .0
            }
            Ok(HouseMoveCommitFault::Rollback) => {
                let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                crate::durability::with_commit_transport_loss(armed, write).await
            }
            Err(_) => write.await,
        }
    };
    let result = write.await.checkout_outcome();
    use super::super::session_ingress::WriteState;
    if matches!(result, CheckoutOutcome::Acquired(Ok(_))) {
        super::super::record_committed();
        admission
            .states
            .command_ingress
            .record_write(command_ref, WriteState::Committed);
        admission
            .states
            .attack
            .lock()
            .await
            .forget_weapon(actor, command.game_session_id);
    }
    match result {
        CheckoutOutcome::Acquired(Ok(_)) => LoopMoveResult::Committed,
        CheckoutOutcome::Acquired(Err(error)) => refused(error),
        CheckoutOutcome::Busy(busy) => LoopMoveResult::HolderBusy(busy),
        CheckoutOutcome::Failed(error) => {
            if matches!(
                error,
                crate::durability::DurabilityError::CommitOutcomeUnknown
            ) {
                admission
                    .states
                    .command_ingress
                    .record_write(command_ref, WriteState::IssuedUnknown);
            }

            crate::gameplay_transport::report_checkout_failure(&error);
            LoopMoveResult::Unknown
        }
    }
}
