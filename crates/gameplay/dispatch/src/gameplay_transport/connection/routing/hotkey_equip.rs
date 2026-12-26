use crate::gameplay_transport::{ReceiptOutcome, WriteState};
use super::super::{
    AdmittedSession, ContainerViewState, ExactActorRef, FreshAdmissionAuthority, SessionItemView,
    UseCommand,
};
use super::Dispatch;
use crate::gameplay_transport::item_use::from_memory::StoredItems;
use crate::gameplay_transport::{hotkey_equip::RejectionStage, item_move};
use oteryn_protocol_oteryn::{
    ClientCommandView,
    hotkey_equip::{CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1, TieredRequest},
    item_view::ItemMoveOutcome,
};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
    views: &mut Option<ContainerViewState>,
) -> Result<Dispatch, crate::durability::HolderBusy> {
    let tiered = admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1);
    let Some(TieredRequest {
        request,
        upgrade_tier,
    }) = TieredRequest::decode_selected(tiered, command.payload)
    else {
        RejectionStage::Payload.log(command.command_id);
        return Ok(Dispatch::ItemMove(
            ItemMoveOutcome::Rejected,
            Vec::new(),
            None,
        ));
    };
    let (Some(view), Some(views)) = (item_view.as_mut(), views.as_mut()) else {
        RejectionStage::ItemView.log(command.command_id);
        return Ok(Dispatch::ItemMove(
            ItemMoveOutcome::Rejected,
            Vec::new(),
            None,
        ));
    };
    if !super::item_move::bind_recovery(authority, admitted, command) {
        return Ok(Dispatch::Interrupted(crate::gameplay_transport::WriteState::not_issued()));
    }
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    let carried = upgrade_tier.is_some()
        || admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1);
    let known = Box::pin(authority.hotkey_equip_from_memory(
        actor,
        command,
        request,
        carried,
        upgrade_tier,
    ))
    .await;
    // The owner reads the stored items, so it needs what the player was shown before.
    if known.is_none() && authority.before_stored_items(*admitted).await == StoredItems::Behind {
        // Nothing ran yet, so the press is repeated once the save is through.
        return Ok(Dispatch::Retry(
            crate::gameplay_transport::HolderBusy::deadline(),
        ));
    }
    let outcome = if let Some(outcome) = known {
        crate::gameplay_transport::record_committed();
        ReceiptOutcome::Committed(outcome)
    } else if let Some(tier) = upgrade_tier {
        authority
            .hotkey_equip_tiered(actor, command, request, tier)
            .await?
    } else if carried {
        authority
            .hotkey_equip_carried(actor, command, request)
            .await?
    } else {
        authority.hotkey_equip(actor, command, request).await?
    };
    let outcome = match outcome {
        ReceiptOutcome::Committed(outcome) => outcome,
        ReceiptOutcome::NotIssued => return Ok(Dispatch::Interrupted(WriteState::not_issued())),
        ReceiptOutcome::ReceiptReadFailed(error) => {
            return Ok(Dispatch::Interrupted(WriteState::ReceiptReadFailed(error)));
        }
        ReceiptOutcome::IssuedUnknown(pending) => {
            return Ok(Dispatch::Interrupted(WriteState::IssuedUnknown(pending)));
        }
    };
    let mut deltas = Vec::new();
    if outcome == ItemMoveOutcome::Moved {
        deltas.extend(item_move::moved(authority, actor, command, view).await);
        deltas.extend(
            super::item_move::refresh_projection(authority, actor, admitted, views, view).await,
        );
    }
    admitted.continuity.item_view = view.continuity();
    Ok(Dispatch::ItemMove(outcome, deltas, None))
}
