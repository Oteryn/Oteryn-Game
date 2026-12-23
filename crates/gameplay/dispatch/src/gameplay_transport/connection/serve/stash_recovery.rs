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
    if crate::durability::holder_deadline().is_some() {
        // Leave the live route's checkout and issuance scopes before reading
        // the receipt. The serve loop retains this original and its fence.
        crate::gameplay_transport::record_unresolved();
        crate::gameplay_transport::park_command(crate::gameplay_transport::HolderBusy::deadline());
        return Ok(Dispatch::Interrupted(
            crate::gameplay_transport::current_write(),
        ));
    }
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

/// Settle a retained original that `reconcile` found no receipt for. Its owner reads again
/// under the recovery fence and the command's locks, after any COMMIT still in flight, so
/// a second miss proves that nothing was written and the command ends rejected.
pub(in crate::gameplay_transport) async fn settle_absent(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> Result<bool, DurabilityError> {
    use crate::gameplay_transport::{depot_search, stash as stash_reply};
    let commands = &owner.states.command_ingress;
    let Some(pending) = commands.pending_owner_receipt(session) else {
        return Ok(true);
    };
    let (fence, wire) = (pending.fence, pending.payload.as_slice());
    let command = crate::foundation::CommandRef::new(fence.game_session_id, pending.command);
    let (root, character) = (owner.root, owner.character);
    let (status, payload) = match pending.command_type {
        stash::COMMAND_TYPE_STASH_INTENT => {
            let (intent, _) =
                stash::decode_stash_query(wire).map_err(|_| DurabilityError::InvalidStoredState)?;
            let receipt = root
                .read_stash_conversion_receipt(character, fence, command, wire)
                .await?;
            let reply = match receipt {
                Some(receipt) => stash_reply::receipt_reply(intent.page, receipt),
                None => stash_reply::rejected_reply(intent.page),
            };
            stash_reply::encode_command_reply(&reply)
                .map_err(|_| DurabilityError::InvalidStoredState)?
        }
        stash::COMMAND_TYPE_STASH_ROW_ACTION => root
            .read_stash_row_receipt(character, fence, command, wire)
            .await?
            .map_or((CommandStatus::Rejected, Vec::new()), |payload| {
                (CommandStatus::Accepted, payload)
            }),
        COMMAND_TYPE_DEPOT_SEARCH => {
            let receipt = root
                .read_depot_search_receipt(character, fence, command, wire)
                .await?;
            let reply = depot_search::settled_reply(receipt);
            let payload = oteryn_protocol_oteryn::depot_search::encode_reply(&reply)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            // A live refusal of command 182 is also an accepted command with this outcome.
            (CommandStatus::Accepted, payload)
        }
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    Ok(commands
        .complete_owner_receipt(&pending, status == CommandStatus::Rejected, &payload)
        .is_some())
}

#[inline(never)]
pub(super) fn probe_issued<'a>(
    authority: &'a impl FreshAdmissionAuthority,
    admitted: &'a AdmittedSession,
    command: ClientCommandView<'a>,
    deadline: tokio::time::Instant,
) -> std::pin::Pin<Box<impl Future<Output = routing::receipt::Replay> + 'a>> {
    Box::pin(async move {
        use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure, checkout_outcome};
        if !covers(command.command_type) {
            return routing::receipt::replay(authority, admitted, command, deadline).await;
        }
        let read = crate::gameplay_transport::within_operation(
            deadline,
            authority.replay_or_fence(*admitted, command),
        )
        .await
        .unwrap_or(Err(DurabilityError::RootPassDeadlineExceeded));
        Ok(match read {
            Err(error) if let Some(busy) = checkout_outcome(&error) => return Err(busy),
            Err(DurabilityError::RootPassDeadlineExceeded) => {
                ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Deadline)
            }
            Ok(receipt) => match receipt_dispatch(command, receipt) {
                Ok(Some(dispatch)) => ReceiptOutcome::Committed(dispatch),
                Ok(None) => ReceiptOutcome::not_issued(),
                Err(_) => ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable),
            },
            Err(_) => ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable),
        })
    })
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
    receipt_dispatch(command, receipt)
}

fn receipt_dispatch(
    command: ClientCommandView<'_>,
    receipt: Option<CommandReceipt>,
) -> Result<Option<Dispatch>, DurabilityError> {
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
