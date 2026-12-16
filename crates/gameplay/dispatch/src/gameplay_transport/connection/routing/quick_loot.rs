use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority, SessionItemView};
use super::Dispatch;
use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::{
    ClientCommandView,
    quick_loot::{self as wire, QuickLootRefusal},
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
    let invalid = || {
        Dispatch::Reply(
            CommandStatus::Rejected,
            wire::encode_quick_loot_refusal(QuickLootRefusal::InvalidRequest),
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
            return Some(invalid());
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
        let resolve_ground_corpse = |handle| match items?.table().resolve_ground_use(handle)? {
            transport::item_view::ItemKey::Entity(identity) | transport::item_view::ItemKey::Instance(identity) => Some(identity),
            _ => None,
        };
        if let Ok(request) = wire::decode_quick_loot_view_request(command.payload, resolve_ground_corpse) {
            if request.action != wire::QuickLootAction::Click {
                return Some(invalid());
            }
            // The Channel translates the visible identity while retaining the original wire receipt.
            let (status, payload) = authority.quick_loot_wire(*admitted, use_command, request).await?;
            return Some(Dispatch::Reply(status, payload));
        }
        let Ok(request) = wire::decode_quick_loot_view_request(command.payload, resolve) else {
            return Some(invalid());
        };
        if request.action != wire::QuickLootAction::Click {
            return Some(invalid());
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
        return Some(invalid());
    }
    let (status, payload) = authority
        .quick_loot_wire(*admitted, use_command, request)
        .await?;
    Some(Dispatch::Reply(status, payload))
}
