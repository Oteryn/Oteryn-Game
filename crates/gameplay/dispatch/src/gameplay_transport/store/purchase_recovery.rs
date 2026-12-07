//! Preserve a foreground purchase while its existing journal/outbox owns fulfilment.
use super::*;
use crate::durability::{DurabilityError, store::StoreDurabilityError};
use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure};
use std::sync::Mutex;

#[derive(Clone, Default)]
pub(in crate::gameplay_transport) struct Recovery(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    journal: Option<PurchaseRequest>,
    platform: bool,
    token: bool,
    failure: bool,
    definitive: bool,
    issues: usize,
    owns_command: bool,
    original: Option<(AdmittedSession, u32, Vec<u8>)>,
    recovering: bool,
}

tokio::task_local! {
    static PURCHASE: Recovery;
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static STALL_ANSWER_WRITE: ();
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
            state.issues += 1;
            state.definitive = false;
        }
    });
    if owns_command {
        super::super::record_unresolved();
    }
}

/// Only the retained original owner may retry under its reconnectable session.
pub(super) fn recovering(admitted: AdmittedSession) -> bool {
    PURCHASE
        .try_with(|recovery| {
            recovery.0.lock().is_ok_and(|state| {
                state.recovering
                    && state.original.as_ref().is_some_and(|(original, _, _)| {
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
    super::super::flag_checkout_ref(error);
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
        // Journals and product reservations precede purchase issuance. Their
        // existing retry owners retain them after a sequenced read refusal.
        value_write = state.owns_command && (state.token || state.platform);
        if value_write {
            state.issues += 1;
            state.definitive = false;
        }
    });
    if value_write {
        super::super::command_write::record_house_commit_issue(command);
    }
}

pub(in crate::gameplay_transport) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let (Some(fence), Ok(id)) = (admitted.item_fence, CommandId::new(command_id)) else {
        return ReceiptOutcome::Committed(REJECTED);
    };
    let command = CommandRef::new(admitted.game_session_id, id);
    let recovery = Recovery::default();
    if let Ok(mut state) = recovery.0.lock() {
        state.owns_command = true;
        state.original = Some((admitted, command_type, payload.to_vec()));
    }
    let ingress = &owner.states.command_ingress;
    if ingress.remember_use_wire(command, payload).is_none() {
        return ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
    }
    ingress.set_use_receipt(
        command,
        Some(super::super::session_ingress::UseReceipt::StorePurchase(
            fence,
            recovery.clone(),
        )),
    );
    let reply = PURCHASE
        .scope(
            recovery.clone(),
            crate::durability::observe_store_command_commit(
                command,
                issued,
                super::execute(owner, admitted, command_id, command_type, payload),
            ),
        )
        .await;
    if reply.0 == CommandStatus::Accepted {
        super::super::record_committed();
        return ReceiptOutcome::Committed(reply);
    }
    let Ok(state) = recovery.0.lock() else {
        return super::super::command_write::unresolved_write()
            .unwrap_or(ReceiptOutcome::ReceiptReadFailed(
                ReceiptReadFailure::RetainedOwner,
            ))
            .map(|()| REJECTED);
    };
    if state.issues > 0 && !(state.definitive && state.issues == 1 && !state.platform) {
        return super::super::command_write::unresolved_write()
            .unwrap_or(ReceiptOutcome::ReceiptReadFailed(
                ReceiptReadFailure::RetainedOwner,
            ))
            .map(|()| REJECTED);
    }
    if state.failure && !state.definitive {
        ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable)
    } else {
        ReceiptOutcome::Committed(reply)
    }
}

pub(in crate::gameplay_transport) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
    recovery: &Recovery,
) -> Option<()> {
    let (admitted, command_type, payload) = {
        let mut state = recovery.0.lock().ok()?;
        // Actual purchase issuance always retained its validated journal first.
        state.journal.as_ref()?;
        let original = state.original.clone()?;
        if original.0.game_session_id != command.game_session_id() {
            return None;
        }
        state.recovering = true;
        original
    };
    // The original Store owner replays its exact request, journal and complete
    // fulfilment. A saved Platform answer alone cannot prove item delivery.
    let (status, payload) = PURCHASE
        .scope(
            recovery.clone(),
            super::execute(
                owner,
                admitted,
                command.command_id().get(),
                command_type,
                &payload,
            ),
        )
        .await;
    if status != CommandStatus::Accepted {
        return None;
    }
    wire::decode_purchase_result(&payload).ok()?;
    owner
        .states
        .command_ingress
        .complete_reconciled(command, false, &payload)
}

/// Read-only commands share error classification without acquiring a purchase owner.
pub(in crate::gameplay_transport) async fn read_execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
    if reply.0 == CommandStatus::Rejected && recovery.0.lock().is_ok_and(|state| state.failure) {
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
