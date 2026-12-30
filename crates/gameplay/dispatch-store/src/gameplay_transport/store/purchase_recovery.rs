//! Preserve a foreground purchase while its existing journal/outbox owns fulfilment.
pub use oteryn_gameplay_dispatch_core::gameplay_transport::store::purchase_recovery::Recovery;
use oteryn_gameplay_dispatch_core::gameplay_transport::store::purchase_recovery::State;

use super::host::Completion;
use super::host::{ReceiptOutcome, ReceiptReadFailure};
use super::*;
use crate::durability::{DurabilityError, store::StoreDurabilityError};

tokio::task_local! {
    static PURCHASE: Recovery;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_ANSWER_WRITE: ();
    pub static LOSE_TOKEN_COMMIT: ();
    pub static NONCOMMIT_PROBE_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

fn update(f: impl FnOnce(&mut State)) {
    let _ = PURCHASE.try_with(|recovery| {
        if let Ok(mut state) = recovery.0.lock() {
            f(&mut state);
        }
    });
}

pub(super) fn journal(request: &PurchaseRequest, token: bool) {
    update(|state| {
        state.journal = Some(request.clone());
        state.token = token;
    });
}

/// Capture a v2 Prey request before its reservation can commit.
pub(super) fn prey_v2(id: &str, request: &[u8]) {
    update(|state| state.prey_v2 = Some((id.to_owned(), request.to_vec())));
}

/// Capture a validated request before waiting for the Platform client.
pub(super) fn platform(
    _binding: &rules::PurchaseStoreOffer,
    request: &PurchaseRequest,
    _world: [u8; 16],
    _currency: &str,
    _unit: &str,
) {
    journal(request, false);
}

/// The remote purchase can debit from this point; waiting for its client lock cannot.
pub(super) fn platform_sent() {
    let mut owns_command = false;
    update(|state| {
        owns_command = state.owns_command;
        state.platform = true;
        if owns_command {
            state.issued = true;
            state.attempt_value_issued = true;
            state.definitive = false;
        }
    });
    if owns_command {
        super::host::record_unresolved();
    }
}

/// Only the retained original owner may retry under its reconnectable session.
pub(super) fn recovering(admitted: AdmittedSession) -> bool {
    PURCHASE
        .try_with(|recovery| {
            recovery.0.lock().is_ok_and(|state| {
                state.recovering
                    && state.original.as_ref().is_some_and(|(original, _, _, _)| {
                        original.game_session_id == admitted.game_session_id
                            && original.item_fence == admitted.item_fence
                    })
            })
        })
        .unwrap_or(false)
}

pub(super) fn flag(error: &StoreDurabilityError) {
    if let StoreDurabilityError::Unavailable(error) = error {
        flag_durable(error);
    }
}

pub(super) fn flag_durable(error: &DurabilityError) {
    super::host::flag_checkout_ref(error);
    update(|state| {
        state.failure = true;
        state.definitive = matches!(
            error,
            DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout
        );
    });
}

fn issued(command: CommandRef) {
    let mut value_write = false;
    update(|state| {
        // A reservation COMMIT can authorize a later debit. Its lost acknowledgement
        // belongs to this command just as a debit or delivery COMMIT does.
        value_write = state.owns_command;
        if value_write {
            state.issued = true;
            state.attempt_value_issued = true;
            state.definitive = false;
        }
    });
    if value_write {
        super::host::record_house_commit_issue(command);
    }
}

pub async fn execute(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
    modal: Option<Completion>,
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let (Some(fence), Ok(id)) = (admitted.item_fence, CommandId::new(command_id)) else {
        return ReceiptOutcome::Committed(REJECTED);
    };
    let command = CommandRef::new(admitted.game_session_id, id);
    let Some(recovery) =
        owner
            .host
            .bind_store_purchase(command, fence, command_type, payload, || {
                let recovery = Recovery::default();
                if let Ok(mut state) = recovery.0.lock() {
                    state.modal = modal;
                    state.owns_command = true;
                    state.original = Some((admitted, command, command_type, payload.to_vec()));
                }
                recovery
            })
    else {
        return ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::RetainedOwner);
    };
    run_attempt(owner, admitted, command, command_type, payload, &recovery).await
}

/// Both entry and resume preserve the same issue facts and classify the final attempt.
///
/// A busy holder met after the first write no longer parks the command: its wake can only end
/// the connection. The purchase waits here and repeats from its journal, for at most one
/// command window over all attempts. The wait holds no runtime lock.
async fn run_attempt(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command: CommandRef,
    command_type: u32,
    payload: &[u8],
    recovery: &Recovery,
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let modal = {
        let Ok(state) = recovery.0.lock() else {
            return unresolved();
        };
        state.modal.clone()
    };
    let attempt = || {
        super::host::observe_parking(Box::pin(one_attempt(
            owner,
            admitted,
            command,
            command_type,
            payload,
            recovery,
            modal.as_ref(),
        )))
    };
    let (mut outcome, mut busy) = attempt().await;
    if busy.is_some() && recovery.repeats_while_connected(&outcome) {
        (outcome, busy) = with_repeat_window(async {
            let window = super::host::AdmissionRetryBudget::for_command(owner.root);
            while busy.is_some()
                && recovery.repeats_while_connected(&outcome)
                && window
                    .retries_unavailable(super::host::AdmissionRefusal::Unavailable)
                    .await
            {
                (outcome, busy) = attempt().await;
            }
            (outcome, busy)
        })
        .await;
    }
    if let Some(busy) = busy {
        super::host::park_command(busy);
    }
    match modal {
        Some(modal) => {
            crate::gameplay_transport::server_modal::store::settle(&modal, owner.owners, outcome)
        }
        None => outcome,
    }
}

/// Runs the repeats of a purchase with one command window. A command that was parked before its
/// first write runs its turn under the deadline it was parked with; that deadline is spent, so
/// the repeats would get no wait at all and the connection would close on an issued purchase.
async fn with_repeat_window<F: Future>(repeats: F) -> F::Output {
    let full = tokio::time::Instant::now() + super::host::COMMAND_HOLDER_WINDOW;
    if crate::durability::holder_deadline().is_some_and(|deadline| deadline < full) {
        super::host::with_fresh_command_window(repeats).await
    } else {
        repeats.await
    }
}

async fn one_attempt(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command: CommandRef,
    command_type: u32,
    payload: &[u8],
    recovery: &Recovery,
    modal: Option<&Completion>,
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let terminal = {
        let Ok(state) = recovery.0.lock() else {
            return unresolved();
        };
        state.delivery_refused || state.restore_conflict
    };
    if terminal {
        classify_attempt(owner, recovery, REJECTED).await
    } else {
        checkout_attempt(
            owner,
            admitted,
            command,
            command_type,
            payload,
            recovery,
            modal,
        )
        .await
    }
}

async fn checkout_attempt(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command: CommandRef,
    command_type: u32,
    payload: &[u8],
    recovery: &Recovery,
    modal: Option<&Completion>,
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let (pending_noncommit_probe, was_issued, token, journal, prey_v2, recovering) = {
        let Ok(mut state) = recovery.0.lock() else {
            return unresolved();
        };
        if !state.pending_noncommit_probe {
            state.failure = false;
            state.definitive = false;
            state.attempt_value_issued = false;
        }
        (
            state.pending_noncommit_probe,
            state.issued,
            state.token,
            state.journal.clone(),
            state.prey_v2.clone(),
            state.recovering,
        )
    };
    // A token purchase has one atomic writer. After possible issuance it can
    // only settle from the original receipt, including a locked miss.
    if pending_noncommit_probe || (was_issued && token) {
        return resolve_noncommit_probe(owner, recovery).await;
    }
    if was_issued {
        // Continue fulfilment only for a durably accepted request. In particular,
        // a failed first reservation may never lead to a first Platform debit here.
        if let Some((id, request)) = prey_v2 {
            match owner.root.has_prey_store_v2_purchase(id, request).await {
                Ok(true) => {}
                Ok(false) => return ReceiptOutcome::Committed(REJECTED),
                Err(error) => {
                    flag_durable(&error);
                    return unresolved();
                }
            }
        } else {
            let Some(journal) = journal else {
                return unresolved();
            };
            match owner.root.read_store_purchase_state(journal).await {
                Ok(Some(_)) => {}
                Ok(None) | Err(StoreDurabilityError::ConflictingBinding) => {
                    return ReceiptOutcome::Committed(REJECTED);
                }
                Err(error) => {
                    flag(&error);
                    return unresolved();
                }
            }
        }
        // The session may have been replaced while this connection waited. Its successor
        // finishes the purchase through receipt recovery.
        if !recovering && super::gameplay_fence(owner, admitted).await.is_none() {
            return unresolved();
        }
    }
    let (execute_type, execute_payload) = match modal {
        Some(modal) => (wire::COMMAND_TYPE_STORE_PURCHASE, modal.purchase.as_slice()),
        None => (command_type, payload),
    };
    let reply = PURCHASE
        .scope(
            recovery.clone(),
            crate::durability::observe_store_command_commit(
                command,
                issued,
                super::execute(
                    owner,
                    admitted,
                    command.command_id().get(),
                    execute_type,
                    execute_payload,
                ),
            ),
        )
        .await;
    classify_attempt(owner, recovery, reply).await
}

fn unresolved() -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    super::host::unresolved_write()
        .unwrap_or(ReceiptOutcome::ReceiptReadFailed(
            ReceiptReadFailure::RetainedOwner,
        ))
        .map(|()| REJECTED)
}

async fn classify_attempt(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    recovery: &Recovery,
    reply: (CommandStatus, Vec<u8>),
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let (delivery_refused, restore_conflict, admitted) = {
        let Ok(state) = recovery.0.lock() else {
            return unresolved();
        };
        (
            state.delivery_refused,
            state.restore_conflict,
            state.original.as_ref().map(|original| original.0),
        )
    };
    if restore_conflict || delivery_refused {
        let Some(admitted) = admitted else {
            return unresolved();
        };
        super::host::record_committed();
        let code = if restore_conflict {
            wire::StorePurchaseCode::OfferUnavailable
        } else {
            wire::StorePurchaseCode::PaidAwaitingDelivery
        };
        return ReceiptOutcome::Committed(purchase_refusal(
            admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1),
            code,
        ));
    }
    if reply.0 == CommandStatus::Accepted {
        super::host::record_committed();
        return ReceiptOutcome::Committed(reply);
    }
    {
        let Ok(mut state) = recovery.0.lock() else {
            return unresolved();
        };
        if state.definitive && state.attempt_value_issued && state.token && !state.platform {
            // Keep this fact through unreadable receipts and later resume turns.
            // Recovery must finish the probe instead of reissuing the debit.
            state.pending_noncommit_probe = true;
        } else if state.issued {
            return unresolved();
        } else if state.failure && !state.definitive {
            return ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
        } else {
            return ReceiptOutcome::Committed(reply);
        }
    }
    resolve_noncommit_probe(owner, recovery).await
}

async fn resolve_noncommit_probe(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    recovery: &Recovery,
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let journal = {
        let Ok(state) = recovery.0.lock() else {
            return unresolved();
        };
        let Some(journal) = state.journal.clone() else {
            return unresolved();
        };
        journal
    };
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(barrier) = NONCOMMIT_PROBE_BARRIER.try_with(std::sync::Arc::clone) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    // A replay may also COMMIT after reading an earlier saved debit. Serialize
    // with its request lock before treating the retry's rollback as absence.
    match owner.root.read_store_purchase_answer(journal).await {
        Ok(Some(bytes)) if wire::decode_purchase_result(&bytes).is_ok() => {
            super::host::record_committed();
            ReceiptOutcome::Committed((CommandStatus::Accepted, bytes))
        }
        Ok(None) => ReceiptOutcome::Committed(REJECTED),
        Ok(Some(_)) => unresolved(),
        Err(error) => {
            flag(&error);
            unresolved()
        }
    }
}

pub async fn recover(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    command: CommandRef,
    recovery: &Recovery,
) -> Option<()> {
    let (was_issued, original) = {
        let mut state = recovery.0.lock().ok()?;
        let original = state.original.clone()?;
        if original.1 != command {
            return None;
        }
        state.recovering = true;
        (state.issued, original)
    };
    if !was_issued {
        return owner.host.complete_reconciled(command, true, &[]);
    }
    let (admitted, original, command_type, payload) = original;
    // The original Store owner replays its exact request, journal and complete
    // fulfilment. A saved Platform answer alone cannot prove item delivery.
    match run_attempt(owner, admitted, original, command_type, &payload, recovery).await {
        ReceiptOutcome::Committed((status, payload)) => {
            if status == CommandStatus::Accepted
                && command_type == wire::COMMAND_TYPE_STORE_PURCHASE
            {
                let selected = |id| admitted.continuity.selected_capabilities.contains(id);
                wire::decode_purchase_result_with_reason(
                    selected(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1),
                    selected(wire::CAPABILITY_STORE_REFUSAL_REASON_V1),
                    &payload,
                )
                .ok()?;
            }
            owner
                .host
                .complete_reconciled(command, status == CommandStatus::Rejected, &payload)
        }
        ReceiptOutcome::NotIssued
        | ReceiptOutcome::ReceiptReadFailed(_)
        | ReceiptOutcome::IssuedUnknown(_) => None,
    }
}

/// Read-only commands share error classification without acquiring a purchase owner.
pub async fn read_execute(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let recovery = Recovery::default();
    let reply = PURCHASE
        .scope(
            recovery.clone(),
            super::execute(owner, admitted, command_id, command_type, payload),
        )
        .await;
    // A read the holder refused has no answer to settle: committing its refusal would leave
    // the command unresolved instead of parked for its retry.
    if recovery.0.lock().is_ok_and(|state| state.failure) || super::host::pending_holder_busy() {
        ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable)
    } else {
        ReceiptOutcome::Committed(reply)
    }
}

pub(super) fn read_failure() {
    update(|state| state.failure = true);
}

pub(super) fn flag_protocol(_: &ProtocolError) {
    read_failure();
}
/// Without the negotiated Store extension, preserve the legacy empty refusal.
pub fn purchase_refusal(selected: bool, code: wire::StorePurchaseCode) -> (CommandStatus, Vec<u8>) {
    if !selected {
        return REJECTED;
    }
    match wire::encode_purchase_result_selected(true, &super::refusal(code)) {
        Ok(bytes) => (CommandStatus::Rejected, bytes),
        Err(_) => REJECTED,
    }
}

/// The paid purchase is neither applied nor refused yet. The command settles with
/// that answer, and the same purchase request answers with the outcome later.
pub(super) fn processing() {
    update(|state| state.delivery_refused = true);
}

pub(super) fn refused(reason: wire::StoreRefusalReason) {
    update(|state| state.refusal = Some(reason));
}

pub(super) fn refusal_reason() -> Option<wire::StoreRefusalReason> {
    PURCHASE
        .try_with(|recovery| recovery.0.lock().ok().and_then(|state| state.refusal))
        .ok()
        .flatten()
}

pub(super) fn restore_conflict() {
    update(|state| state.restore_conflict = true);
}

/// Called only after the delivery owner has returned a proven noncommit.
pub(super) fn delivery_failure(error: &StoreDurabilityError) {
    if matches!(error, StoreDurabilityError::ConflictingOperation) {
        restore_conflict();
        return;
    }
    flag(error);
    let refused = matches!(
        error,
        StoreDurabilityError::AuthorityRejected
            | StoreDurabilityError::Inbox(
                crate::durability::character_inbox::RewardClaimInboxError::CapacityExceeded
            )
            | StoreDurabilityError::Unavailable(
                DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout
            )
    );
    if refused {
        update(|state| state.delivery_refused = true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paid_pending_refusal_keeps_legacy_command_bytes_without_capability_753() {
        assert_eq!(
            purchase_refusal(false, wire::StorePurchaseCode::PaidAwaitingDelivery),
            (CommandStatus::Rejected, Vec::new())
        );
        assert_eq!(
            purchase_refusal(true, wire::StorePurchaseCode::PaidAwaitingDelivery),
            (CommandStatus::Rejected, vec![8, 7])
        );
        let offered = super::super::with_store_offer(&[], true);
        assert!(
            offered
                .iter()
                .any(|cap| cap.id == 753 && cap.requires == [154])
        );
        assert!(
            offered
                .iter()
                .any(|cap| cap.id == 802 && cap.requires == [154])
        );
        assert!(
            !super::super::with_store_offer(&[], false)
                .iter()
                .any(|cap| cap.id == 753)
        );
    }

    /// A14 of the node boot run: a hireling purchase met a busy holder after its reservation had
    /// committed, in the turn of a parked command, and closed the connection without a repeat.
    #[tokio::test(start_paused = true)]
    async fn repeats_after_a_parked_turn_get_a_full_command_window() {
        let now = tokio::time::Instant::now();
        let full = now + super::super::host::COMMAND_HOLDER_WINDOW;
        let seen = |deadline| {
            crate::durability::with_holder_deadline(
                deadline,
                with_repeat_window(async { crate::durability::holder_deadline() }),
            )
        };
        assert_eq!(seen(now).await, Some(full));
        let resume = full + super::super::host::COMMAND_HOLDER_WINDOW;
        assert_eq!(seen(resume).await, Some(resume));
        assert_eq!(
            with_repeat_window(async { crate::durability::holder_deadline() }).await,
            None
        );
    }

    #[test]
    fn restore_conflict_refusal_preserves_legacy_bytes() {
        assert_eq!(
            purchase_refusal(false, wire::StorePurchaseCode::OfferUnavailable),
            (CommandStatus::Rejected, Vec::new())
        );
    }
}
