use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::durability::command_replay::ReceiptKey;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::house_podium::Request;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, house_podium as wire};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    let flagged = admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_PODIUM_FLAGS_V1);
    let full = admitted.continuity.selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_PODIUM_PROJECTION_V2);
    let request = if full && flagged && command.command_type == wire::COMMAND_SET
        && let Some((set, flags, appearance)) = wire::SetRequest::decode_full(command.payload)
    {
        Some(Request::FullSet(set, flags, appearance))
    } else {
        Request::decode_selected(command.command_type, command.payload, flagged)
    };
    let Some(request) = request else {
        return (command.command_type == wire::COMMAND_SET)
            .then(|| Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    };
    let id = CommandId::new(command.command_id).ok()?;
    let reply = authority
        .house_podium(
            *admitted,
            request,
            ReceiptKey {
                command: CommandRef::new(admitted.game_session_id, id),
                command_type: command.command_type,
                payload: command.payload,
            },
        )
        .await?;
    Some(Dispatch::Reply(CommandStatus::Accepted, reply))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "house_podium/tests.rs"]
mod tests;
