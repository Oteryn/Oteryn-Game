//! Terminal resolution shared by Channel and House command reservations.
use super::*;
use crate::gameplay_transport::WriteState;
use oteryn_protocol_oteryn::{
    ClientCommandView, forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN,
    hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP, item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
    world_object::COMMAND_TYPE_USE_INTENT,
};

use oteryn_gameplay_dispatch_core::gameplay_transport::connection::serve::wake_exit::unissued_refusal;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::serve::wake_exit::{
    ParkedCommandExit, discarded_guard_refusal,
};

/// The shared guard can park every incoming command. Commands with a mechanic
/// refusal use its codec; all other IDs have a Foundation rejection.
pub(crate) fn reject_parked_command(
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    state: WriteState,
    channel_step_expiry: bool,
) -> Result<ParkedCommandExit, &'static str> {
    let selected = admitted.continuity.selected_capabilities;
    let command_type = command.command_type;
    match state {
        // A receipt or an acknowledged writer establishes Moved before
        // projection and other post-commit work can time out.
        WriteState::Committed(())
            if matches!(
                command_type,
                COMMAND_TYPE_ITEM_MOVE_INTENT | COMMAND_TYPE_HOTKEY_EQUIP
            ) =>
        {
            return Ok(ParkedCommandExit::Moved);
        }
        WriteState::IssuedUnknown(pending) => {
            if !pending.matches(admitted.game_session_id, command) {
                return Err("command_receipt_identity_mismatch");
            }
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::Committed(()) => {
            // The protocol has no terminal status for an uncertain write.
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::ReceiptReadFailed(
            crate::gameplay_transport::ReceiptReadFailure::RetainedOwner,
        ) => {
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::ReceiptReadFailed(_)
            if command_type == COMMAND_TYPE_ITEM_MOVE_INTENT
                && admitted.item_fence.is_some_and(|fence| {
                    matches!(
                        fence.runtime_scope,
                        crate::foundation::RuntimeScopeRefV1::Instance { .. }
                    )
                }) =>
        {
            // Command 9 can have several receipt owners in a House.
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::NotIssued | WriteState::ReceiptReadFailed(_) => {}
    }
    if super::command::store_prewrite_command(command_type) {
        return Ok(ParkedCommandExit::Reply(
            CommandStatus::Rejected,
            store_read_refusal_payload(admitted, command_type, state),
        ));
    }
    if routing::npc_trade::packed_command(&selected, command) {
        let (status, payload) = packed_trade_rejection();
        return Ok(ParkedCommandExit::Reply(status, payload));
    }
    if command_type == COMMAND_TYPE_FORGE_WORLD_OPEN {
        return Ok(
            match routing::forge_world_open::refusal_status(*admitted, command.payload) {
                Some(status) => {
                    ParkedCommandExit::Reply(CommandStatus::Accepted, status.encode().to_vec())
                }
                None => ParkedCommandExit::Unregistered,
            },
        );
    }
    unissued_refusal(selected, command_type, channel_step_expiry)
}

pub(super) fn store_read_refusal_payload(
    admitted: &AdmittedSession,
    command_type: u32,
    state: WriteState,
) -> Vec<u8> {
    use oteryn_protocol_oteryn::{refusal_detail::RefusalDetail, store};
    if matches!(state, WriteState::ReceiptReadFailed(_))
        && matches!(
            command_type,
            store::COMMAND_TYPE_STORE_CATALOGUE_PAGE
                | store::browse::COMMAND_TYPE
                | store::browse::COMMAND_TYPE_RECENT
        )
    {
        crate::gameplay_transport::store::refused(*admitted, RefusalDetail::Unavailable).1
    } else {
        Vec::new()
    }
}

pub(super) fn resolve(
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    state: WriteState,
    channel_step_expiry: bool,
    item_view: Option<&mut SessionItemView>,
) -> Result<Dispatch, ServeEnd> {
    if command.command_type == oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT
        && matches!(
            state,
            WriteState::NotIssued
                | WriteState::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable
                        | crate::gameplay_transport::ReceiptReadFailure::Deadline
                )
        )
        && admitted
            .continuity
            .selected_capabilities
            .command_selected(command.command_type)
    {
        let page = oteryn_protocol_oteryn::stash::decode_stash_query(command.payload)
            .map_or(0, |(intent, _)| intent.page);
        return Ok(Dispatch::Stash(
            crate::gameplay_transport::stash::rejected_reply(page),
        ));
    }
    let exit = super::reject_parked_command(admitted, command, state, channel_step_expiry)
        .map_err(ServeEnd::ControlLost)?;
    Ok(match exit {
        ParkedCommandExit::Reply(status, payload) => Dispatch::Reply(status, payload),
        ParkedCommandExit::Step(step) => Dispatch::Step(step, 0),
        ParkedCommandExit::Moved => {
            if let Some(view) = item_view {
                view.defer_move_projection();
            }
            Dispatch::ItemMove(ItemMoveOutcome::Moved, Vec::new(), None)
        }
        ParkedCommandExit::RecoverReceipt => {
            return Err(ServeEnd::CommandRecovery("command_receipt_unresolved"));
        }
        ParkedCommandExit::Unregistered => Dispatch::Unregistered,
    })
}

/// Normalize a route that preserved the command but could not finish its
/// current turn. Both serve loops send the result through their usual sequence.
pub(super) fn finish(
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    result: Dispatch,
    write: WriteState,
    item_view: Option<&mut SessionItemView>,
    commands: Option<&crate::gameplay_transport::session_ingress::SessionCommandStream>,
) -> Result<Dispatch, ServeEnd> {
    if command.command_type == COMMAND_TYPE_USE_INTENT
        && match write {
            WriteState::IssuedUnknown(pending) => {
                pending.matches(admitted.game_session_id, command)
            }
            WriteState::ReceiptReadFailed(_) => true,
            _ => false,
        }
        && let Dispatch::Use(ref outcome) = result
        && commands
            .is_some_and(|commands| commands.has_proven_item_use(command, outcome.disposition))
    {
        // The owner handed this exact original's result to the live ingress.
        // The earlier issuance marker no longer requires command recovery.
        return Ok(result);
    }
    match result {
        Dispatch::Interrupted(state) => {
            resolve(admitted, command, write.observe(state), false, item_view)
        }
        // A redispatch can hit a stale source or a preflight refusal before it
        // can establish the pickup receipt. Keep the original reservation.
        _ if (command.command_type == COMMAND_TYPE_ITEM_MOVE_INTENT
            && matches!(write, WriteState::IssuedUnknown(_)))
            || (command.command_type == COMMAND_TYPE_USE_INTENT
                && matches!(
                    write,
                    WriteState::IssuedUnknown(_) | WriteState::ReceiptReadFailed(_)
                )) =>
        {
            resolve(admitted, command, write, false, item_view)
        }
        result => Ok(result),
    }
}
