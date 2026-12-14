use super::super::{AdmittedSession, FreshAdmissionAuthority, SessionItemView};
use super::Dispatch;
use crate::gameplay_transport::item_forge::{is_refused, refusal_detail};
use oteryn_protocol_oteryn::{
    ClientCommandView, CommandStatus,
    item_forge::{RefusalReason, Request},
};
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: Option<&SessionItemView>,
) -> Option<Dispatch> {
    let invalid = || refusal(admitted, RefusalReason::InvalidRequest);
    // An unproven write returns None, so the serve loop leaves the original
    // reservation pending for receipt recovery.
    let bytes = if command.command_type
        == oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY
    {
        if !command.payload.is_empty() {
            return Some(invalid());
        }
        authority
            .item_forge_balance(*admitted, command.command_id)
            .await?
    } else {
        let Some(request) = Request::decode(command.payload) else {
            return Some(invalid());
        };
        authority
            .item_forge(*admitted, command.command_id, request, item_view)
            .await?
    };
    Some(reply(bytes))
}

pub(super) fn refusal(admitted: &AdmittedSession, reason: RefusalReason) -> Dispatch {
    reply(refusal_detail(admitted, reason).unwrap_or_default())
}

pub(super) fn reply(bytes: Vec<u8>) -> Dispatch {
    Dispatch::Reply(
        if is_refused(&bytes) {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        },
        bytes,
    )
}
