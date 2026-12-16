use super::super::{AdmittedSession, ExactActorRef, FreshAdmissionAuthority};
use super::Dispatch;
use crate::durability::DurabilityError;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, depot_search as wire};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    let Ok(request) = wire::decode_request(command.payload) else {
        return Some(Dispatch::Unregistered);
    };
    let reply = match authority
        .depot_search_on_wire(actor, *admitted, command.command_id, request, command.payload)
        .await
    {
        Ok(reply) => reply,
        Err(DurabilityError::CommitOutcomeUnknown
            | DurabilityError::CommitTransactionTimeout
            | DurabilityError::RootTaskFailed
            | DurabilityError::InvalidStoredState) if matches!(request, wire::Request::Retrieve { .. }) => return None,
        Err(_) => crate::gameplay_transport::depot_search::rejected(),
    };
    Some(match wire::encode_reply(&reply) {
        Ok(bytes) => Dispatch::Reply(CommandStatus::Accepted, bytes),
        Err(_) => Dispatch::Unregistered,
    })
}
