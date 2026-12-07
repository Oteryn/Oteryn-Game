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
    platform: Option<PlatformPurchase>,
    token: bool,
    failure: bool,
    definitive: bool,
    issues: usize,
    owns_command: bool,
}

struct PlatformPurchase {
    binding: rules::PurchaseStoreOffer,
    world: [u8; 16],
    currency: String,
    unit: String,
}

tokio::task_local! {
    static PURCHASE: Recovery;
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

pub(super) fn platform(
    binding: &rules::PurchaseStoreOffer,
    request: &PurchaseRequest,
    world: [u8; 16],
    currency: &str,
    unit: &str,
) {
    journal(request, false);
    update(|state| {
        state.platform = Some(PlatformPurchase {
            binding: binding.clone(),
            world,
            currency: currency.into(),
            unit: unit.into(),
        });
    });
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
        value_write = state.owns_command && (state.token || state.platform.is_some());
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
    if state.issues > 0 && !(state.definitive && state.issues == 1 && state.platform.is_none()) {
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
    let (journal, token, platform) = {
        let state = recovery.0.lock().ok()?;
        let Some(journal) = state.journal.clone() else {
            return owner
                .states
                .command_ingress
                .complete_reconciled(command, true, &[]);
        };
        let platform = state.platform.as_ref().map(|p| {
            (
                p.binding.clone(),
                p.world,
                p.currency.clone(),
                p.unit.clone(),
            )
        });
        (journal, state.token, platform)
    };
    let mut answer = owner
        .root
        .read_store_purchase_answer(journal.clone())
        .await
        .inspect_err(flag)
        .ok()?;
    if answer.is_none() && !token {
        let (binding, world, currency, unit) = platform?;
        let platform = owner.store.as_ref()?;
        let result =
            request_platform_purchase(platform, &binding, &journal, world, &currency, &unit)
                .await?;
        answer = retain_platform_answer(owner, &binding, &journal, &result, None).await;
    }
    let Some(answer) = answer else {
        // Token debit and its answer share one transaction. An observed absence
        // after its holder returned proves the debit did not commit.
        return owner
            .states
            .command_ingress
            .complete_reconciled(command, true, &[]);
    };
    let result = if token {
        wire::decode_purchase_result(&answer).ok()?
    } else {
        let answer: RetainedAnswer = serde_json::from_slice(&answer).ok()?;
        let code = answer.code()?;
        wire::StorePurchaseResult {
            code,
            order_id: answer.order_id.as_deref().and_then(uuid_bytes),
            operation_id: answer.operation_ids.first().and_then(|id| uuid_bytes(id)),
        }
    };
    owner.states.command_ingress.complete_reconciled(
        command,
        false,
        &wire::encode_purchase_result(&result).ok()?,
    )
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
