//! Claim an exact native Inbox item using the Platform-issued CLAIM identity.
use super::{ComposedFreshAdmission, gameplay_fence, receipt_outbox, uuid_text, wire};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::native_admission_source::store::{OperationCursor, OperationKind};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

const FOREGROUND_PLATFORM_BUDGET: Duration = Duration::from_secs(2);

pub(in crate::gameplay_transport) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: wire::StoreInboxClaimRequest,
    payload: &[u8],
) -> Result<wire::StoreClaimReceipt, super::super::WriteState> {
    use super::super::{ReceiptReadFailure, WriteState};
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
    let platform = owner.store.as_ref().ok_or_else(not_issued)?;
    #[cfg(test)]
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
    #[cfg(test)]
    if matches!(&lookup, Err(crate::durability::store::StoreDurabilityError::Unavailable(error))
        if error.holder_busy().is_some())
        && let Ok(probe) = CLAIM_LOOKUP_PROBE.try_with(std::sync::Arc::clone)
    {
        probe.refused.notify_one();
        probe.continue_refused.notified().await;
    }
    let (delivery, operation, item) = if let Some(binding) = lookup
        .inspect_err(super::flag_claim_checkout)
        .map_err(|_| read_failed())?
    {
        binding
    } else {
        // The outbox worker discovers claims across all pages. A command can
        // find a newly issued claim on the first page within its remaining budget.
        let account = uuid_text(&account);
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
                if intent.account_id == account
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
        receipt_outbox::remember_claim(owner.root, &intent)
            .await
            .ok_or_else(read_failed)?;
        read()
            .await
            .inspect_err(super::flag_claim_checkout)
            .map_err(|_| read_failed())?
            .ok_or_else(not_issued)?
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
    let (receipt, unit) = if let Some(source) = source {
        owner
            .states
            .command_ingress
            .remember_use_wire(command, payload)
            .ok_or_else(not_issued)?;
        owner.states.command_ingress.set_use_receipt(
            command,
            Some(
                crate::gameplay_transport::session_ingress::UseReceipt::StoreClaim(
                    fence.item_fence(),
                    Recovery {
                        item,
                        delivery,
                        operation,
                        fulfilment: request.fulfilment_unit_id.clone(),
                        source_only: true,
                    },
                ),
            ),
        );
        source
    } else {
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or_else(not_issued)?;
        let permit = super::super::flag_lane_checkout(
            owner.try_spell_lane_permit().await.checkout_outcome(),
        )
        .ok_or_else(read_failed)?;
        owner
            .states
            .command_ingress
            .remember_use_wire(command, payload)
            .ok_or_else(not_issued)?;
        owner.states.command_ingress.set_use_receipt(
            command,
            Some(
                crate::gameplay_transport::session_ingress::UseReceipt::StoreClaim(
                    fence.item_fence(),
                    Recovery {
                        item,
                        delivery,
                        operation,
                        fulfilment: request.fulfilment_unit_id.clone(),
                        source_only: false,
                    },
                ),
            ),
        );
        #[cfg(test)]
        if let Ok(probe) = CLAIM_RETRIEVAL_PROBE.try_with(std::sync::Arc::clone) {
            probe.before_retrieval.notify_one();
            probe.continue_retrieval.notified().await;
        }
        let weights = NativeItemWeights(native).for_admission(owner);
        let outcome = crate::durability::observe_house_command_commit(
            super::super::command_write::record_house_commit_issue,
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
            ),
        );
        #[cfg(test)]
        let outcome = if LOSE_RETRIEVAL_ACK.try_with(|_| ()).is_ok() {
            let (result, reached) = crate::durability::with_stalled_commit_response(outcome).await;
            assert!(reached, "fault must reach the actual retrieval COMMIT");
            result
        } else {
            outcome.await
        };
        #[cfg(not(test))]
        let outcome = outcome.await;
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
                return Err(
                    super::super::command_write::unresolved_write().unwrap_or_else(read_failed)
                );
            }
            Err(error) => {
                super::super::flag_checkout_ref(&error);
                return Err(read_failed());
            }
        }
    };

    super::super::record_committed();
    // The worker republishes from the durable move when this attempt runs out
    // of time or the original generation needs reconciliation.
    let _ = timeout_at(deadline, async {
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

    Ok(wire::StoreClaimReceipt {
        operation_id: operation,
        fulfilment_unit_id: request.fulfilment_unit_id,
        result: wire::StoreClaimCode::Committed,
        recovery_generation: receipt
            .recovery_generation
            .parse()
            .map_err(|_| read_failed())?,
        decided_at_unix_ms: receipt
            .decided_at
            .parse::<u64>()
            .map_err(|_| read_failed())?
            .checked_mul(1_000)
            .ok_or_else(read_failed)?,
    })
}

/// The original command owns this exact retrieval, including after control loss.
#[derive(Clone)]
pub(in crate::gameplay_transport) struct Recovery {
    item: [u8; 16],
    delivery: [u8; 16],
    operation: [u8; 16],
    fulfilment: String,
    source_only: bool,
}

pub(in crate::gameplay_transport) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
            .inspect_err(super::super::flag_checkout_ref)
            .ok()?
    };
    let ingress = &owner.states.command_ingress;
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
    let reply = wire::StoreClaimReceipt {
        operation_id: recovery.operation,
        fulfilment_unit_id: recovery.fulfilment.clone(),
        result: wire::StoreClaimCode::Committed,
        recovery_generation: receipt.recovery_generation.parse().ok()?,
        decided_at_unix_ms: receipt.decided_at.parse::<u64>().ok()?.checked_mul(1_000)?,
    };
    ingress.complete_reconciled(command, false, &wire::encode_claim_receipt(&reply).ok()?)
}

#[cfg(test)]
#[derive(Default)]
pub(in crate::gameplay_transport) struct ClaimLookupProbe {
    pub lookup: tokio::sync::Notify,
    pub continue_lookup: tokio::sync::Notify,
    pub refused: tokio::sync::Notify,
    pub continue_refused: tokio::sync::Notify,
    pub redispatched: tokio::sync::Notify,
    entered: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static CLAIM_LOOKUP_PROBE: std::sync::Arc<ClaimLookupProbe>;
    pub(in crate::gameplay_transport) static LOSE_RETRIEVAL_ACK: ();
}
#[cfg(test)]
#[derive(Default)]
pub(in crate::gameplay_transport) struct ClaimRetrievalProbe {
    pub before_retrieval: tokio::sync::Notify,
    pub continue_retrieval: tokio::sync::Notify,
}
#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static CLAIM_RETRIEVAL_PROBE: std::sync::Arc<ClaimRetrievalProbe>;
}
