//! W18 explicit House rotation dispatch, separate from ordinary USE.
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, house_rotation as wire};
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1)
    {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let Some(request) = wire::Request::decode(command.payload) else {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    };
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
    }
    let rotate = matches!(request, wire::Request::Rotate(_));
    let reply = match authority
        .house_rotation(*admitted, command.command_id, request)
        .await
    {
        Some(reply) => reply,
        None if rotate => {
            return Some(super::super::serve::integrity::refusal(
                &admitted.continuity.selected_capabilities,
                command.command_type,
            ));
        }
        None => return None,
    };
    Some(Dispatch::Reply(CommandStatus::Accepted, reply.encode()?))
}
