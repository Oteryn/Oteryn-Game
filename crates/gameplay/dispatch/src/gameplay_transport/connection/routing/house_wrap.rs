use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::item_view::{ItemHandleTable, ItemKey};
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, house_wrap as wire};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    handles: Option<&ItemHandleTable>,
) -> Option<Dispatch> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_FURNITURE_WRAP_V1)
    {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let with_handles = admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1);
    if let Some(page) = wire::decode_catalogue_query(command.payload) {
        return Some(
            match authority.house_furniture_catalogue(*admitted, page).await? {
                Ok(catalogue) => {
                    let payload = if with_handles {
                        catalogue
                            .encode_with_handles(|item| handles?.handle(&ItemKey::Instance(item)))?
                    } else {
                        catalogue.encode()?
                    };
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
            return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
        };
        let current = handles.and_then(|table| match request.action {
            wire::Action::Wrap => table.resolve_on_map(handle),
            wire::Action::Unwrap => table.resolve(handle),
        });
        if current != Some(ItemKey::Instance(request.item)) {
            return Some(Dispatch::Reply(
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
            return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
        };
        request
    };
    let reply = authority
        .house_wrap(*admitted, command.command_id, request)
        .await?;
    let status = match reply {
        wire::Reply::Committed(_) => CommandStatus::Accepted,
        wire::Reply::Refused(_) => CommandStatus::Rejected,
    };
    Some(Dispatch::Reply(status, reply.encode()))
}

fn decode_request(selected: bool, payload: &[u8]) -> Option<wire::Request> {
    selected.then(|| wire::Request::decode(payload)).flatten()
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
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
