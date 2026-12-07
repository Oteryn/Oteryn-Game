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

pub(super) async fn finish(
    authority: &impl FreshAdmissionAuthority,
    dispatch: Option<Dispatch>,
    admitted: &AdmittedSession,
    commands: &SessionCommandStream,
    command: ClientCommandView<'_>,
) -> Result<Dispatch, ServeEnd> {
    if let Some(dispatch) = dispatch {
        return Ok(dispatch);
    }
    let fence = admitted.item_fence.ok_or(ServeEnd::Disconnected)?;
    commands
        .retain_owner_receipt(fence, command)
        .ok_or(ServeEnd::Disconnected)?;
    // Use the same original identity on this socket and on a replacement.
    // A miss, mismatch or unreadable receipt must leave the ordinal pending.
    owner_reply(authority, *admitted, command)
        .await
        .map_err(|_| ServeEnd::Disconnected)?
        .ok_or(ServeEnd::Disconnected)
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
    let Some(reply) = owner_reply(
        authority,
        AdmittedSession {
            item_fence: Some(pending.fence),
            ..original
        },
        command,
    )
    .await?
    else {
        return Ok(false);
    };
    let (status, payload) = match reply {
        Dispatch::Stash(reply) => crate::gameplay_transport::stash::encode_command_reply(&reply)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        Dispatch::Reply(status, payload) => (status, payload),
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    Ok(commands
        .complete_owner_receipt(&pending, status == CommandStatus::Rejected, &payload)
        .is_some())
}

async fn owner_reply(
    authority: &impl FreshAdmissionAuthority,
    original: AdmittedSession,
    command: ClientCommandView<'_>,
) -> Result<Option<Dispatch>, DurabilityError> {
    // This read settles a retained original after the writer or during resume.
    // Its read failure must leave the ordinal pending for the recovery owner.
    let budget = crate::gameplay_transport::AdmissionRetryBudget::for_command_with_optional_root(
        authority.item_move_holder_root(),
    );
    let read = budget.retry_durability("command_receipt_probe", || {
        authority.replay_or_fence(original, command)
    });
    let receipt = tokio::time::timeout(crate::gameplay_transport::COMMAND_HOLDER_WINDOW, read)
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
    Ok(match (command.command_type, receipt) {
        (stash::COMMAND_TYPE_STASH_INTENT, Some(CommandReceipt::Stash(receipt))) => {
            let (intent, _) = stash::decode_stash_query(command.payload)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            Some(Dispatch::Stash(
                crate::gameplay_transport::stash::receipt_reply(intent.page, receipt),
            ))
        }
        (
            stash::COMMAND_TYPE_STASH_ROW_ACTION | COMMAND_TYPE_DEPOT_SEARCH,
            Some(CommandReceipt::Payload(payload)),
        ) => Some(Dispatch::Reply(CommandStatus::Accepted, payload)),
        _ => None,
    })
}
