use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::{ReceiptReadFailure, WriteState, current_write};
use crate::gameplay_transport::item_view::{ItemHandleTable, ItemKey};
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, house_wrap as wire};

/// The owner turns a refused holder request into `Stale` or into a catalogue it could not read,
/// and an unreadable database into `Stale` with a recorded failed read. Nothing was stored then,
/// so the player is told that the server is busy.
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    handles: Option<&ItemHandleTable>,
) -> Result<Dispatch, WriteState> {
    let before = current_write();
    crate::durability::track_holder_use(async {
        let result = attempt(authority, admitted, command, handles).await;
        let read_only = wire::decode_catalogue_query(command.payload).is_some();
        if ended_busy(&result, before, read_only) {
            return Ok(Dispatch::Reply(
                CommandStatus::Rejected,
                oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
            ));
        }
        result
    })
    .await
}

fn ended_busy(result: &Result<Dispatch, WriteState>, before: WriteState, read_only: bool) -> bool {
    let write = current_write();
    if write.has_issued_write() || matches!(result, Ok(Dispatch::Reply(CommandStatus::Accepted, _)))
    {
        return false;
    }
    let read_failed_now = result.is_ok()
        && !matches!(before, WriteState::ReceiptReadFailed(_))
        && matches!(write, WriteState::ReceiptReadFailed(_));
    read_failed_now || crate::durability::checkout_refusal_ended_attempt(read_only).is_some()
}

async fn attempt<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    handles: Option<&ItemHandleTable>,
) -> Result<Dispatch, WriteState> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_FURNITURE_WRAP_V1)
    {
        return Ok(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let with_handles = admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1);
    if let Some(page) = wire::decode_catalogue_query(command.payload) {
        let Some(result) = authority.house_furniture_catalogue(*admitted, page).await else {
            catalogue_unanswered("content");
            return Err(WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable));
        };
        return Ok(
            match result {
                Ok(catalogue) => {
                    let payload = if with_handles {
                        catalogue
                            .encode_with_handles(|item| handles?.handle(&ItemKey::Instance(item)))
                    } else {
                        catalogue.encode()
                    }.ok_or_else(|| {
                        catalogue_unanswered("encoding");
                        WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable)
                    })?;
                    Dispatch::Reply(CommandStatus::Accepted, payload)
                }
                Err(refusal) => Dispatch::Reply(
                    CommandStatus::Rejected,
                    wire::Reply::Refused(refusal).encode(),
                ),
            },
        );
    }
    let request = if with_handles {
        let Some((request, handle)) = wire::Request::decode_with_handle(command.payload) else {
            return Ok(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
        };
        let current = handles.and_then(|table| match request.action {
            wire::Action::Wrap => table.resolve_on_map(handle),
            wire::Action::Unwrap => table.resolve(handle),
        });
        if current != Some(ItemKey::Instance(request.item)) {
            return Ok(Dispatch::Reply(
                CommandStatus::Rejected,
                wire::Reply::Refused(wire::Refusal::Stale).encode(),
            ));
        }
        request
    } else {
        let Some(request) = decode_request(
            admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_HOUSE_FURNITURE_WRAP_V1),
            command.payload,
        ) else {
            return Ok(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
        };
        request
    };
    if let Some(ledger) = authority.session_commands() {
        let id = crate::foundation::CommandId::new(command.command_id)
            .map_err(|_| WriteState::not_issued())?;
        let reference = crate::foundation::CommandRef::new(admitted.game_session_id, id);
        if ledger.remember_use_wire(reference, command.payload).is_none() {
            return Err(WriteState::not_issued());
        }
    }
    let Some(reply) = authority.house_wrap(*admitted, command.command_id, request).await else {
        return Err(WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable));
    };
    let status = match reply {
        wire::Reply::Committed(_) => CommandStatus::Accepted,
        wire::Reply::Refused(_) => CommandStatus::Rejected,
    };
    Ok(Dispatch::Reply(status, reply.encode()))
}

/// The list ends in a rejection without a reason, so the log keeps the cause.
fn catalogue_unanswered(cause: &str) {
    crate::gameplay_transport::operator_event(&format!(
        "event=house_wrap_failed stage=catalogue outcome=unanswered error={cause}"
    ));
}

fn decode_request(selected: bool, payload: &[u8]) -> Option<wire::Request> {
    selected.then(|| wire::Request::decode(payload)).flatten()
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_unreadable_database_is_busy_and_a_real_refusal_or_a_write_is_not() {
        use crate::gameplay_transport::{command_write, with_command_write};
        let stale = || {
            Ok(Dispatch::Reply(
                CommandStatus::Rejected,
                wire::Reply::Refused(wire::Refusal::Stale).encode(),
            ))
        };
        let unread = WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
        for (start, fails, busy) in [
            (WriteState::not_issued(), true, true),
            (WriteState::not_issued(), false, false),
            // The failed read of an earlier attempt says nothing about this refusal.
            (unread, false, false),
            (WriteState::Committed(()), true, false),
        ] {
            let told = with_command_write(start, async {
                let before = current_write();
                if fails {
                    command_write::record_read_failed();
                }
                ended_busy(&stale(), before, false)
            });
            assert_eq!(told.await.0, busy);
        }
    }

    #[test]
    fn house_wrap_route_requires_capability_and_exact_payload() {
        let request = wire::Request {
            action: wire::Action::Wrap,
            item: [1; 16],
            expected_revision: 1,
            acl_revision: 1,
            position: [1, 2, 7],
        };
        assert_eq!(decode_request(true, &request.encode()), Some(request));
        assert!(decode_request(false, &request.encode()).is_none());
        assert!(decode_request(true, &[0; 45]).is_none());
        assert!(decode_request(true, &request.encode()[..44]).is_none());
    }
}
