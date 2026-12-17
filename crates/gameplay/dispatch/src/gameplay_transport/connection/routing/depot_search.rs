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
    let result = authority
        .depot_search_on_wire(actor, *admitted, command.command_id, request, command.payload)
        .await;
    route_result(request, result)
}

fn route_result(
    request: wire::Request,
    result: Result<wire::Reply, DurabilityError>,
) -> Option<Dispatch> {
    let reply = match result {
        Ok(reply) => reply,
        Err(DurabilityError::CommitOutcomeUnknown
            | DurabilityError::CommitTransactionTimeout) if matches!(request, wire::Request::Retrieve { .. }) => return None,
        Err(_) => crate::gameplay_transport::depot_search::rejected(),
    };
    Some(match wire::encode_reply(&reply) {
        Ok(bytes) => Dispatch::Reply(CommandStatus::Accepted, bytes),
        Err(_) => Dispatch::Unregistered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrieve_only_recovers_ambiguous_commit_failures() -> Result<(), String> {
        let request = wire::Request::Retrieve { client_id: 37109, all: true };
        for error in [DurabilityError::CommitOutcomeUnknown, DurabilityError::CommitTransactionTimeout] {
            assert!(route_result(request, Err(error)).is_none());
        }
        for error in [DurabilityError::RootTaskFailed, DurabilityError::InvalidStoredState] {
            let Some(Dispatch::Reply(CommandStatus::Accepted, bytes)) = route_result(request, Err(error)) else {
                return Err("definitive retrieve failure must give a wire rejection".into());
            };
            assert_eq!(wire::decode_reply(&bytes).map_err(|error| format!("{error:?}"))?.outcome, wire::Outcome::Rejected);
        }
        Ok(())
    }
}
