use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::house_podium::Request;
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView};
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, house_podium as wire};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    items: Option<&SessionItemView>,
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
        Request::FullSet(set, flags, appearance)
    } else {
        let payload;
        let command = if matches!(
            command.command_type,
            wire::COMMAND_QUERY | wire::COMMAND_PROJECTION
        ) && let wire::QueryItem::Handle(handle) = wire::QueryItem::decode(command.payload)?
        {
            let ItemKey::Instance(item) = items?.resolve(handle)? else {
                return None;
            };
            payload = item;
            ClientCommandView {
                payload: &payload,
                ..command
            }
        } else {
            command
        };
        Request::decode_selected(command.command_type, command.payload, flagged)?
    };
    let reply = authority.house_podium(*admitted, request).await?;
    Some(Dispatch::Reply(CommandStatus::Accepted, reply))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "house_podium/tests.rs"]
mod tests;
