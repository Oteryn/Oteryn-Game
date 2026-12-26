use super::super::serve::busy_attempt;
use super::super::{AdmittedSession, ExactActorRef, FreshAdmissionAuthority};
use super::Dispatch;
use crate::durability::DurabilityError;
use crate::gameplay_transport::{current_write, database_unreadable};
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
    if let Err(error) = &result
        && let Some(busy) = busy_attempt(error, !matches!(request, wire::Request::Retrieve { .. }))
    {
        return Some(busy);
    }
    // Apart from a commit with an unknown result, the owner returns only the error of a read
    // made before any write.
    if let Err(error) = &result
        && database_unreadable(error)
        && !current_write().has_issued_write()
    {
        return Some(Dispatch::Reply(
            CommandStatus::Rejected,
            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
        ));
    }
    let reply = match result {
        Ok(reply) => reply,
        Err(DurabilityError::CommitOutcomeUnknown
            | DurabilityError::CommitTransactionTimeout) if matches!(request, wire::Request::Retrieve { .. }) => return None,
        Err(_) => crate::gameplay_transport::depot_search::rejected(),
    };
    // The owner reports a refused holder request as a rejection. That request is repeated under
    // the command's own deadline; a retrieval only when it never had the holder.
    if reply.outcome == wire::Outcome::Rejected
        && let Some(busy) = crate::durability::checkout_refusal_ended_attempt(!matches!(
            request,
            wire::Request::Retrieve { .. }
        ))
    {
        return Some(Dispatch::Retry(busy));
    }
    Some(match wire::encode_reply(&reply) {
        Ok(bytes) => Dispatch::Reply(CommandStatus::Accepted, bytes),
        Err(_) => Dispatch::Unregistered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_refused_holder_repeats_the_request_and_a_real_rejection_does_not() {
        for request in [
            wire::Request::Open { after: 0 },
            wire::Request::Search { client_id: 37109 },
            wire::Request::Detail { client_id: 37109, tier: 0 },
            wire::Request::Retrieve { client_id: 37109, all: true },
        ] {
            let rejected = || Ok(crate::gameplay_transport::depot_search::rejected());
            let refused = crate::durability::track_holder_use(async {
                crate::durability::note_refused_checkout_for_test();
                route_result(request, rejected())
            })
            .await;
            assert!(matches!(refused, Some(Dispatch::Retry(_))), "{request:?}");
            let answered =
                crate::durability::track_holder_use(async { route_result(request, rejected()) })
                    .await;
            assert!(
                matches!(answered, Some(Dispatch::Reply(CommandStatus::Accepted, _))),
                "{request:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_unreadable_database_is_busy_and_a_possible_write_is_not() {
        use crate::durability::SqlxFailureClass as Class;
        use crate::gameplay_transport::{WriteState, with_command_write};
        for request in [
            wire::Request::Open { after: 0 },
            wire::Request::Retrieve {
                client_id: 37109,
                all: true,
            },
        ] {
            for class in [
                Class::RetryableStatement,
                Class::ServerCondition,
                Class::Transport,
            ] {
                let failed = || Err(DurabilityError::Database(class));
                assert!(
                    matches!(
                        route_result(request, failed()),
                        Some(Dispatch::Reply(CommandStatus::Rejected, payload))
                            if payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
                    ),
                    "{request:?}"
                );
                let written = with_command_write(WriteState::Committed(()), async {
                    route_result(request, failed())
                });
                assert!(
                    matches!(
                        written.await.0,
                        Some(Dispatch::Reply(CommandStatus::Accepted, _))
                    ),
                    "{request:?}"
                );
            }
            // A statement that is wrong itself fails again, so it stays a rejection.
            assert!(matches!(
                route_result(request, Err(DurabilityError::Database(Class::Data))),
                Some(Dispatch::Reply(CommandStatus::Accepted, _))
            ));
        }
    }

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
