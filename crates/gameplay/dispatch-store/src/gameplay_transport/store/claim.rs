//! Claim an exact native Inbox item using the Platform-issued CLAIM identity.
use super::host::AdmittedSession;
use super::host::NativeItemWeights;
use super::{Hosted, StoreHost, gameplay_fence, uuid_text, wire};
use crate::foundation::{CommandId, CommandRef};
use crate::native_admission_source::store::{OperationCursor, OperationKind};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

const FOREGROUND_PLATFORM_BUDGET: Duration = Duration::from_secs(2);

pub async fn execute(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command_id: u64,
    request: wire::StoreInboxClaimRequest,
    payload: &[u8],
) -> Result<wire::StoreClaimReceipt, super::host::WriteState> {
    use super::host::{ReceiptReadFailure, WriteState};
    let not_issued = || WriteState::not_issued();
    let read_failed = || WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
    let deadline = Instant::now() + FOREGROUND_PLATFORM_BUDGET;
    let account = admitted.controller.ok_or_else(not_issued)?.account_id;
    let fence = gameplay_fence(owner, admitted)
        .await
        .ok_or_else(read_failed)?;
    let world = *admitted.world_id.as_bytes();
    let character = *fence.character_id.as_bytes();
    let read = || {
        owner.root.read_store_claim_operation(
            account,
            character,
            world,
            request.fulfilment_unit_id.clone(),
        )
    };
    let platform = owner.host.store().ok_or_else(not_issued)?;
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(probe) = CLAIM_LOOKUP_PROBE.try_with(std::sync::Arc::clone) {
        if !probe
            .entered
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            probe.lookup.notify_one();
            probe.continue_lookup.notified().await;
        } else {
            probe.redispatched.notify_one();
        }
    }
    let lookup = read().await;
    #[cfg(any(test, feature = "test-support"))]
    if matches!(&lookup, Err(crate::durability::store::StoreDurabilityError::Unavailable(error))
        if error.holder_busy().is_some())
        && let Ok(probe) = CLAIM_LOOKUP_PROBE.try_with(std::sync::Arc::clone)
    {
        probe.refused.notify_one();
        probe.continue_refused.notified().await;
    }
    let (delivery, operation, item, discovered) = if let Some(binding) = lookup
        .inspect_err(super::flag_claim_checkout)
        .map_err(|_| read_failed())?
    {
        let (delivery, operation, item) = binding;
        (delivery, operation, item, false)
    } else {
        // The outbox worker discovers claims across all pages. A command can
        // find a newly issued claim on the first page within its remaining budget.
        let account_text = uuid_text(&account);
        let intent = timeout_at(deadline, async {
            let page = platform
                .lock()
                .await
                .list_pending(&OperationCursor::default())
                .await
                .ok()?;
            for pending in page.entries {
                if pending.operation_kind != OperationKind::Claim {
                    continue;
                }
                let Ok(intent) = platform
                    .lock()
                    .await
                    .read_intent(OperationKind::Claim, &pending.operation_id)
                    .await
                else {
                    continue;
                };
                if intent.account_id == account_text
                    && intent.entitlement_id == request.fulfilment_unit_id
                {
                    return Some(intent);
                }
            }
            None
        })
        .await
        .map_err(|_| WriteState::ReceiptReadFailed(ReceiptReadFailure::Deadline))?
        .ok_or_else(read_failed)?;
        if intent.unit_kind != "ITEM" || intent.quantity.is_none_or(|quantity| quantity == 0) {
            return Err(not_issued());
        }
        let delivery = super::uuid_bytes(
            intent
                .delivery_operation_id
                .as_deref()
                .ok_or_else(not_issued)?,
        )
        .ok_or_else(not_issued)?;
        let operation = super::uuid_bytes(&intent.operation_id).ok_or_else(not_issued)?;
        let item = owner
            .root
            .read_store_claim_item(
                account,
                character,
                world,
                request.fulfilment_unit_id.clone(),
                delivery,
                operation,
            )
            .await
            .inspect_err(super::flag_claim_checkout)
            .map_err(|_| read_failed())?
            .ok_or_else(not_issued)?;
        (delivery, operation, item, true)
    };
    if owner
        .root
        .has_store_restore_conflict(operation)
        .await
        .inspect_err(super::flag_claim_checkout)
        .map_err(|_| read_failed())?
    {
        return Err(not_issued());
    }

    let command = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command_id).map_err(|_| not_issued())?,
    );
    let source = owner
        .root
        .read_store_claim_source(delivery)
        .await
        .inspect_err(super::flag_claim_checkout)
        .map_err(|_| read_failed())?;
    let bind_existing = source.is_some() && discovered;
    let (receipt, unit) = if let Some(source) = source {
        owner
            .host
            .remember_use_wire(command, payload)
            .ok_or_else(not_issued)?;
        owner.host.set_use_receipt(
            command,
            Some(super::host::UseReceipt::StoreClaim(
                fence.item_fence(),
                Recovery {
                    item,
                    delivery,
                    operation,
                    fulfilment: request.fulfilment_unit_id.clone(),
                    source_only: true,
                },
            )),
        );
        source
    } else {
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or_else(not_issued)?;
        let permit = super::host::flag_lane_checkout(
            owner.host.try_spell_lane_permit().await.checkout_outcome(),
        )
        .ok_or_else(read_failed)?;
        owner
            .host
            .remember_use_wire(command, payload)
            .ok_or_else(not_issued)?;
        owner.host.set_use_receipt(
            command,
            Some(super::host::UseReceipt::StoreClaim(
                fence.item_fence(),
                Recovery {
                    item,
                    delivery,
                    operation,
                    fulfilment: request.fulfilment_unit_id.clone(),
                    source_only: false,
                },
            )),
        );
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(probe) = CLAIM_RETRIEVAL_PROBE.try_with(std::sync::Arc::clone) {
            probe.before_retrieval.notify_one();
            probe.continue_retrieval.notified().await;
        }
        let weights = NativeItemWeights(native).for_admission(owner);
        let outcome = crate::durability::observe_house_command_commit(
            super::host::record_house_commit_issue,
            owner.root.commit_store_inbox_retrieval(
                &permit,
                owner.character,
                owner.holder,
                fence.item_fence(),
                command,
                &weights,
                item,
                delivery,
                payload,
                operation,
            ),
        );
        #[cfg(any(test, feature = "test-support"))]
        let outcome = if LOSE_RETRIEVAL_ACK.try_with(|_| ()).is_ok() {
            let (result, reached) = crate::durability::with_stalled_commit_response(outcome).await;
            assert!(reached, "fault must reach the actual retrieval COMMIT");
            result
        } else {
            outcome.await
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let outcome = outcome.await;
        #[cfg(any(test, feature = "test-support"))]
        let outcome = if matches!(&outcome, Ok(Ok(Some(_))))
            && super::LOSE_INBOX_CLAIM_COMMIT_ACK.try_with(|()| ()).is_ok()
        {
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        } else {
            outcome
        };
        match outcome {
            Ok(Ok(Some(source))) => source,
            Ok(_)
            | Err(
                crate::durability::DurabilityError::CommitRejected
                | crate::durability::DurabilityError::CommitTransactionTimeout,
            ) => {
                return Err(not_issued());
            }
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown) => {
                super::host::record_unresolved();
                let unresolved = || super::host::unresolved_write().unwrap_or_else(read_failed);
                #[cfg(any(test, feature = "test-support"))]
                if super::FAIL_INBOX_CLAIM_INLINE_RECEIPT_READ
                    .try_with(|()| ())
                    .is_ok()
                    || LOSE_RETRIEVAL_ACK.try_with(|()| ()).is_ok()
                {
                    return Err(unresolved());
                }
                owner
                    .root
                    .recover_store_inbox_claim(
                        owner.character,
                        fence.item_fence(),
                        command,
                        delivery,
                        operation,
                        item,
                    )
                    .await
                    .inspect_err(super::host::flag_checkout_ref)
                    .map_err(|_| unresolved())?
                    .ok_or_else(unresolved)?
            }
            Err(error) => {
                super::host::flag_checkout_ref(&error);
                return Err(read_failed());
            }
        }
    };

    super::host::record_committed();
    // The worker republishes from the durable move when this attempt runs out
    // of time or the original generation needs reconciliation.
    let _ = timeout_at(deadline, async {
        if bind_existing {
            owner
                .root
                .remember_store_claim_operation(
                    delivery,
                    operation,
                    receipt.account_id.clone(),
                    request.fulfilment_unit_id.clone(),
                )
                .await
                .ok()?;
            if read().await.ok()?? != (delivery, operation, item) {
                return None;
            }
        }
        let intent = platform
            .lock()
            .await
            .read_intent(OperationKind::Claim, &uuid_text(&operation))
            .await
            .ok()?;
        if intent.account_id != receipt.account_id
            || intent.entitlement_id != receipt.fulfilment_unit_id
        {
            return None;
        }
        let mut client = platform.lock().await;
        let bytes = client
            .claim_receipt(
                &intent,
                &receipt.character_id,
                &receipt.world_id,
                &unit,
                &receipt.recovery_generation,
                &receipt.decided_at,
            )
            .ok()?;
        client.publish_receipt(&bytes).await.ok()
    })
    .await;

    committed_receipt(operation, request, &receipt).ok_or_else(read_failed)
}

pub fn committed_receipt(
    operation: [u8; 16],
    request: wire::StoreInboxClaimRequest,
    receipt: &crate::durability::store::DeliveryReceipt,
) -> Option<wire::StoreClaimReceipt> {
    if request.fulfilment_unit_id != receipt.fulfilment_unit_id {
        return None;
    }
    Some(wire::StoreClaimReceipt {
        operation_id: operation,
        fulfilment_unit_id: request.fulfilment_unit_id,
        result: wire::StoreClaimCode::Committed,
        recovery_generation: receipt.recovery_generation.parse().ok()?,
        decided_at_unix_ms: receipt.decided_at.parse::<u64>().ok()?.checked_mul(1_000)?,
    })
}

pub use oteryn_gameplay_dispatch_core::gameplay_transport::store::claim::Recovery;

pub async fn recover(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    command: CommandRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    recovery: &Recovery,
    wire: &[u8],
) -> Option<()> {
    use crate::durability::item_loop_move::DepotSearchRetrieval;
    let result = if recovery.source_only {
        Some(DepotSearchRetrieval::NotFound)
    } else {
        owner
            .root
            .read_store_inbox_retrieval_receipt(
                owner.character,
                fence,
                command,
                recovery.item,
                wire,
            )
            .await
            .inspect_err(super::host::flag_checkout_ref)
            .ok()?
    };
    let ingress = owner.host;
    if matches!(result, None | Some(DepotSearchRetrieval::Retrieved(0))) {
        return ingress.complete_reconciled(command, true, &[]);
    }
    let source = owner
        .root
        .read_store_claim_source(recovery.delivery)
        .await
        .inspect_err(super::flag_claim_checkout)
        .ok()?;
    let Some((receipt, _)) = source else {
        return if !recovery.source_only && result == Some(DepotSearchRetrieval::NotFound) {
            ingress.complete_reconciled(command, true, &[])
        } else {
            None
        };
    };
    let request = wire::decode_inbox_claim_request(wire).ok()?;
    if request.fulfilment_unit_id != recovery.fulfilment {
        return None;
    }
    let reply = committed_receipt(recovery.operation, request, &receipt)?;
    ingress.complete_reconciled(command, false, &wire::encode_claim_receipt(&reply).ok()?)
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct ClaimLookupProbe {
    pub lookup: tokio::sync::Notify,
    pub continue_lookup: tokio::sync::Notify,
    pub refused: tokio::sync::Notify,
    pub continue_refused: tokio::sync::Notify,
    pub redispatched: tokio::sync::Notify,
    entered: std::sync::atomic::AtomicBool,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CLAIM_LOOKUP_PROBE: std::sync::Arc<ClaimLookupProbe>;
    pub static LOSE_RETRIEVAL_ACK: ();
}
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct ClaimRetrievalProbe {
    pub before_retrieval: tokio::sync::Notify,
    pub continue_retrieval: tokio::sync::Notify,
}
#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CLAIM_RETRIEVAL_PROBE: std::sync::Arc<ClaimRetrievalProbe>;
}
