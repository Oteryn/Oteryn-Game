use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority, SessionItemView};
use super::Dispatch;
use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::{
    ClientCommandView,
    quick_loot::{self as wire, encode_quick_loot_result},
};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    items: Option<&SessionItemView>,
) -> Option<Dispatch> {
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
    }
    let refusal = || {
        super::super::serve::integrity::refusal(
            &admitted.continuity.selected_capabilities,
            command.command_type,
        )
    };
    let use_command = transport::connection::UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    let resolve = |handle| match items?.resolve(handle)? {
        transport::item_view::ItemKey::Instance(id) => Some(id),
        _ => None,
    };
    if command.command_type != wire::COMMAND_TYPE_QUICK_LOOT {
        if command.payload.is_empty() || command.payload.len() > wire::MAX_QUICK_LOOT_REQUEST_BYTES
        {
            return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
        }
        let request = wire::decode_quick_loot_view_request(command.payload, resolve)
            .ok()
            .filter(|request| request.action.command_type() == command.command_type);
        let reply = authority
            .quick_loot_destinations(
                *admitted,
                use_command,
                (command.command_type, command.payload),
                request,
            )
            .await;
        return Some(match reply {
            Some((CommandStatus::Rejected, payload)) if payload.is_empty() => refusal(),
            Some((status, payload)) => Dispatch::Reply(status, payload),
            None => return None,
        });
    }
    let Ok(request) = wire::decode_quick_loot_request(command.payload) else {
        let Ok(request) = wire::decode_quick_loot_view_request(command.payload, resolve) else {
            return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
        };
        if request.action != wire::QuickLootAction::Click {
            return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
        }
        // Preserve the original handle payload in the receipt and require the current actor.
        let reply = authority
            .quick_loot_destinations(
                *admitted,
                use_command,
                (command.command_type, command.payload),
                Some(request),
            )
            .await;
        return Some(match reply {
            Some((CommandStatus::Rejected, payload)) if payload.is_empty() => refusal(),
            Some((status, payload)) => Dispatch::Reply(status, payload),
            None => return None,
        });
    };
    if request.action.command_type() != command.command_type {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let (status, result) = authority
        .quick_loot(*admitted, use_command, request)
        .await?;
    if status == CommandStatus::Rejected && result.items.is_empty() {
        return Some(refusal());
    }
    Some(Dispatch::Reply(
        status,
        encode_quick_loot_result(&result).ok()?,
    ))
}

#[cfg(test)]
impl transport::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn test_dispatch_quick_loot_click(
        &self,
        admitted: &AdmittedSession,
        command_id: u64,
        payload: &[u8],
        items: &SessionItemView,
    ) -> Option<(CommandStatus, Vec<u8>)> {
        let command = ClientCommandView {
            command_id,
            command_type: wire::COMMAND_TYPE_QUICK_LOOT,
            payload,
        };
        let dispatch = match super::receipt::replay(self, admitted, command).await.route_if_not_issued() {
            Some(dispatch) => dispatch,
            None => super::receipt::after_probe(admitted.game_session_id, command,
                route(self, admitted, command, Some(items))).await?,
        };
        match dispatch {
            Dispatch::Reply(status, payload) => Some((status, payload)),
            _ => None,
        }
    }
}
