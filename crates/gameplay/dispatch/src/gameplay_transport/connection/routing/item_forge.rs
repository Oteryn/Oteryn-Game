use super::super::{AdmittedSession, FreshAdmissionAuthority, SessionItemView};
use super::Dispatch;
use crate::gameplay_transport::item_forge::refusal_detail;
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
    let invalid = || {
        Dispatch::Reply(
            CommandStatus::Rejected,
            refusal_detail(admitted, RefusalReason::InvalidRequest).unwrap_or_default(),
        )
    };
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
    Some(Dispatch::Reply(
        if bytes.is_empty() || RefusalReason::decode(&bytes).is_some() {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        },
        bytes,
    ))
}
