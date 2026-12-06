//! Shared transport exit and receipt-only recovery for stash mutations.
use super::*;
use crate::durability::{DurabilityError, command_replay::CommandReceipt};
use crate::gameplay_transport::session_ingress::{SessionCommandStream, SessionCommands};
use oteryn_protocol_oteryn::{ClientCommandView, depot_search::COMMAND_TYPE_DEPOT_SEARCH, stash};

pub(super) fn covers(command_type: u32) -> bool {
    matches!(
        command_type,
        stash::COMMAND_TYPE_STASH_INTENT
            | stash::COMMAND_TYPE_STASH_ROW_ACTION
            | COMMAND_TYPE_DEPOT_SEARCH
    )
}

pub(super) fn finish(
    dispatch: Option<Dispatch>,
    admitted: &AdmittedSession,
    commands: &SessionCommandStream,
    command: ClientCommandView<'_>,
) -> Result<Dispatch, ServeEnd> {
    if let Some(dispatch) = dispatch {
        return Ok(dispatch);
    }
    if let Some(fence) = admitted.item_fence {
        commands
            .retain_owner_receipt(fence, command)
            .ok_or(ServeEnd::Disconnected)?;
    }
    Err(ServeEnd::Disconnected)
}

pub(in crate::gameplay_transport) async fn reconcile(
    authority: &impl FreshAdmissionAuthority,
    original: AdmittedSession,
    commands: &SessionCommands,
) -> Result<bool, DurabilityError> {
    let Some(pending) = commands.pending_owner_receipt(original.game_session_id) else {
        return Ok(true);
    };
    let command = ClientCommandView {
        command_id: pending.command.get(),
        command_type: pending.command_type,
        payload: &pending.payload,
    };
    // The original receipt fence was captured on the issuing connection. Use
    // neither the replacement's authority nor its input to reconstruct the result.
    let receipt = authority
        .replay_or_fence(
            AdmittedSession {
                item_fence: Some(pending.fence),
                ..original
            },
            command,
        )
        .await?;
    let (status, payload) = match (pending.command_type, receipt) {
        (stash::COMMAND_TYPE_STASH_INTENT, Some(CommandReceipt::Stash(receipt))) => {
            let (intent, _) = stash::decode_stash_query(command.payload)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            crate::gameplay_transport::stash::encode_command_reply(
                &crate::gameplay_transport::stash::receipt_reply(intent.page, receipt),
            )
            .map_err(|_| DurabilityError::InvalidStoredState)?
        }
        (
            stash::COMMAND_TYPE_STASH_ROW_ACTION | COMMAND_TYPE_DEPOT_SEARCH,
            Some(CommandReceipt::Payload(payload)),
        ) => (CommandStatus::Accepted, payload),
        // A miss or a mismatched receipt still gives no outcome for this
        // issued command. The reservation survives another recovery attempt.
        _ => return Ok(false),
    };
    Ok(commands
        .complete_owner_receipt(&pending, status == CommandStatus::Rejected, &payload)
        .is_some())
}
