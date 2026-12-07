use super::super::{
    AdmittedSession, ContainerViewState, ExactActorRef, FreshAdmissionAuthority, SessionItemView,
    UseCommand,
};
use super::Dispatch;
use crate::gameplay_transport::{
    container_view::refresh,
    hotkey_equip::RejectionStage,
    item_move::{self, ItemMoveStep},
};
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
) -> Option<Dispatch> {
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
        return Some(Dispatch::ItemMove(
            ItemMoveOutcome::Rejected,
            Vec::new(),
            None,
        ));
    };
    let (Some(view), Some(views)) = (item_view.as_mut(), views.as_mut()) else {
        RejectionStage::ItemView.log(command.command_id);
        return Some(Dispatch::ItemMove(
            ItemMoveOutcome::Rejected,
            Vec::new(),
            None,
        ));
    };
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
        ledger.set_use_receipt(
            reference,
            Some(crate::gameplay_transport::session_ingress::UseReceipt::ItemMutation(
                std::sync::Arc::new(crate::gameplay_transport::session_ingress::ItemMutationReceipt::Move),
            )),
        );
    }
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    let outcome = if let Some(tier) = upgrade_tier {
        authority
            .hotkey_equip_tiered(actor, command, request, tier)
            .await?
    } else if admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1)
    {
        authority
            .hotkey_equip_carried(actor, command, request)
            .await?
    } else {
        authority.hotkey_equip(actor, command, request).await?
    };
    let mut deltas = Vec::new();
    if outcome == ItemMoveOutcome::Moved {
        match item_move::moved(authority, actor, command, view).await {
            ItemMoveStep::Result(_, updated) => deltas.extend(updated),
            ItemMoveStep::HolderBusy(busy) => return Some(Dispatch::Retry(busy)),
            ItemMoveStep::Retry => return Some(Dispatch::Retry(crate::gameplay_transport::HolderBusy)),
            ItemMoveStep::Refused(_, _) | ItemMoveStep::Disconnect => return None,
        }
        deltas.extend(
            refresh::refresh(authority, actor, admitted.item_fence, views, view)
                .await
                .ok()?,
        );
    }
    admitted.continuity.item_view = view.continuity();
    Some(Dispatch::ItemMove(outcome, deltas, None))
}
