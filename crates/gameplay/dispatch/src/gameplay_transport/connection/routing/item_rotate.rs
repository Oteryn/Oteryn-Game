use super::super::{AdmittedSession, FreshAdmissionAuthority, SessionItemView, UseOutcome};
use super::Dispatch;
use crate::gameplay_transport::item_rotate::Target;
use oteryn_protocol_oteryn::item_rotate as wire;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, world_object::UseTarget};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    items: Option<&SessionItemView>,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_ITEM_ROTATE_V1)
    {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
    }
    let target = match wire::decode(command.payload) {
        Ok(UseTarget::WorldObject(target)) => Target::Map(target),
        Ok(UseTarget::Item(handle)) => items
            .and_then(|view| view.table().resolve_for_rotate(handle))
            .map_or(Target::Stale, Target::Item),
        _ => return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new())),
    };
    let result = authority
        .rotate_item(*admitted, command.command_id, target, command.payload)
        .await;
    let disposition = match result {
        Some(disposition) => disposition,
        None if admitted.item_fence.is_some_and(|fence| {
            matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            )
        }) =>
        {
            return Some(super::super::serve::integrity::refusal(
                &admitted.continuity.selected_capabilities,
                command.command_type,
            ));
        }
        None => return None,
    };
    Some(Dispatch::Use(UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }))
}
