//! Preserve a foreground purchase while its existing journal/outbox owns fulfilment.
use super::*;
use crate::durability::{DurabilityError, store::StoreDurabilityError};
use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure};
use std::sync::Mutex;

#[derive(Clone, Default)]
pub(in crate::gameplay_transport) struct Recovery(Arc<Mutex<State>>);

impl Recovery {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn was_issued(&self) -> bool {
        self.0.lock().is_ok_and(|state| state.issued)
    }

    pub(in crate::gameplay_transport) fn matches(
        &self,
        command: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        command_type: u32,
        payload: &[u8],
    ) -> bool {
        self.0.lock().is_ok_and(|state| {
            state
                .original
                .as_ref()
                .is_some_and(|(admitted, original, kind, wire)| {
                    *original == command
                        && admitted.item_fence == Some(fence)
                        && *kind == command_type
                        && wire == payload
                })
        })
    }
}

#[derive(Default)]
struct State {
    journal: Option<PurchaseRequest>,
    platform: bool,
    token: bool,
    failure: bool,
    definitive: bool,
    issued: bool,
    attempt_value_issued: bool,
    pending_noncommit_probe: bool,
    owns_command: bool,
    original: Option<(AdmittedSession, CommandRef, u32, Vec<u8>)>,
    recovering: bool,
}

tokio::task_local! {
    static PURCHASE: Recovery;
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static STALL_ANSWER_WRITE: ();
    pub(in crate::gameplay_transport) static LOSE_TOKEN_COMMIT: ();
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
            state.issued = true;
            state.attempt_value_issued = true;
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
            state.issued = true;
            state.attempt_value_issued = true;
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
    let Some(recovery) = owner.states.command_ingress.bind_store_purchase(
        command,
        fence,
        command_type,
        payload,
        || {
            let recovery = Recovery::default();
            if let Ok(mut state) = recovery.0.lock() {
                state.owns_command = true;
                state.original = Some((admitted, command, command_type, payload.to_vec()));
            }
            recovery
        },
    ) else {
        return ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::RetainedOwner);
    };
    run_attempt(owner, admitted, command, command_type, payload, &recovery).await
}

/// Both entry and resume preserve the same issue facts and classify this attempt.
async fn run_attempt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: CommandRef,
    command_type: u32,
    payload: &[u8],
    recovery: &Recovery,
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    let pending_noncommit_probe = {
        let Ok(mut state) = recovery.0.lock() else {
            return unresolved();
        };
        if !state.pending_noncommit_probe {
            state.failure = false;
            state.definitive = false;
            state.attempt_value_issued = false;
        }
        state.pending_noncommit_probe
    };
    if pending_noncommit_probe {
        return resolve_noncommit_probe(owner, recovery).await;
    }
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
                    command_type,
                    payload,
                ),
            ),
        )
        .await;
    match classify_attempt(owner, recovery, reply).await {
        ReceiptOutcome::Committed(reply) => ReceiptOutcome::Committed(reply),
        ReceiptOutcome::NotIssued
        | ReceiptOutcome::ReceiptReadFailed(_)
        | ReceiptOutcome::IssuedUnknown(_) => ReceiptOutcome::Committed(REJECTED),
    }
}

fn unresolved() -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    super::super::command_write::unresolved_write()
        .unwrap_or(ReceiptOutcome::ReceiptReadFailed(
            ReceiptReadFailure::RetainedOwner,
        ))
        .map(|()| REJECTED)
}

async fn classify_attempt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    recovery: &Recovery,
    reply: (CommandStatus, Vec<u8>),
) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
    if reply.0 == CommandStatus::Accepted {
        super::super::record_committed();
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
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
    // A replay may also COMMIT after reading an earlier saved debit. Serialize
    // with its request lock before treating the retry's rollback as absence.
    match owner.root.read_store_purchase_answer(journal).await {
        Ok(Some(bytes)) if wire::decode_purchase_result(&bytes).is_ok() => {
            super::super::record_committed();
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

pub(in crate::gameplay_transport) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
    recovery: &Recovery,
) -> Option<()> {
    let (admitted, original, command_type, payload) = {
        let mut state = recovery.0.lock().ok()?;
        // Actual purchase issuance always retained its validated journal first.
        state.journal.as_ref()?;
        let original = state.original.clone()?;
        if original.1 != command {
            return None;
        }
        state.recovering = true;
        original
    };
    // The original Store owner replays its exact request, journal and complete
    // fulfilment. A saved Platform answer alone cannot prove item delivery.
    match run_attempt(owner, admitted, original, command_type, &payload, recovery).await {
        ReceiptOutcome::Committed((status, payload)) => {
            if status == CommandStatus::Accepted {
                wire::decode_purchase_result(&payload).ok()?;
            }
            owner.states.command_ingress.complete_reconciled(
                command,
                status == CommandStatus::Rejected,
                &payload,
            )
        }
        ReceiptOutcome::NotIssued
        | ReceiptOutcome::ReceiptReadFailed(_)
        | ReceiptOutcome::IssuedUnknown(_) => None,
    }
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
        ReceiptOutcome::Committed(REJECTED)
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
