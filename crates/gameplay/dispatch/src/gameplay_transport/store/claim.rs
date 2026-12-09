//! Claim an exact native Inbox item using the Platform-issued CLAIM identity.
use super::{ComposedFreshAdmission, gameplay_fence, uuid_text, wire};
use crate::durability::DurabilityError;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::native_admission_source::store::{OperationCursor, OperationKind};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

const FOREGROUND_PLATFORM_BUDGET: Duration = Duration::from_secs(2);

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: wire::StoreInboxClaimRequest,
) -> Option<wire::StoreClaimReceipt> {
    let deadline = Instant::now() + FOREGROUND_PLATFORM_BUDGET;
    let account = admitted.controller?.account_id;
    let fence = gameplay_fence(owner, admitted).await?;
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
    let platform = owner.store.as_ref()?;
    let (delivery, operation, item, discovered) = if let Some((delivery, operation, item)) = read().await.inspect_err(super::flag_claim_checkout).ok()? {
        (delivery, operation, item, false)
    } else {
        // The outbox worker scans all pages. A foreground claim can discover
        // its Platform operation without persisting anything before retrieval.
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
        .ok()??;
        if intent.unit_kind != "ITEM" || intent.quantity != Some(1) {
            return None;
        }
        let delivery = super::uuid_bytes(intent.delivery_operation_id.as_deref()?)?;
        let operation = super::uuid_bytes(&intent.operation_id)?;
        let item = owner.root
            .read_store_claim_item(account, character, world, request.fulfilment_unit_id.clone(), delivery, operation)
            .await.inspect_err(super::flag_claim_checkout).ok()??;
        (delivery, operation, item, true)
    };
    if owner
        .root
        .has_store_restore_conflict(operation)
        .await
        .inspect_err(super::flag_claim_checkout)
        .ok()?
    {
        return None;
    }

    let source = owner.root.read_store_claim_source(delivery).await.inspect_err(super::flag_claim_checkout).ok()?;
    let mut check_binding = false;
    let (receipt, unit) = if let Some(source) = source {
        // A normal Inbox move can predate discovery of the Platform CLAIM.
        check_binding = discovered;
        source
    } else {
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
        let native = owner.active_generation?.native_gameplay()?;
        let permit = super::super::flag_lane_checkout(owner.try_spell_lane_permit().await.checkout_outcome())?;
        let original_wire = wire::encode_inbox_claim_request(&request).ok()?;
        owner.states.command_ingress.bind_use_receipt(
            command,
            &original_wire,
            super::super::session_ingress::UseReceipt::StoreInboxClaim {
                fence: fence.item_fence(), delivery, operation, item,
            },
        );
        let result = owner
            .root
            .commit_store_inbox_retrieval(
                &permit,
                owner.character,
                owner.holder,
                fence.item_fence(),
                command,
                &NativeItemWeights(native).for_admission(owner),
                item,
                delivery,
                operation,
            )
            .await;
        #[cfg(test)]
        let result = if matches!(&result, Ok(Ok(Some(_))))
            && super::LOSE_INBOX_CLAIM_COMMIT_ACK.try_with(|()| ()).is_ok()
        {
            Err(DurabilityError::CommitOutcomeUnknown)
        } else {
            result
        };
        match result {
            Ok(result) => result.ok()??,
            Err(DurabilityError::CommitOutcomeUnknown) => {
                super::super::command_write::record_unresolved();
                #[cfg(test)]
                if super::FAIL_INBOX_CLAIM_INLINE_RECEIPT_READ.try_with(|()| ()).is_ok() {
                    return None;
                }
                check_binding = discovered;
                owner.root.read_store_claim_source(delivery).await
                    .inspect_err(super::flag_claim_checkout).ok()??
            }
            Err(error) => {
                super::super::flag_checkout_ref(&error);
                return None;
            }
        }
    };

    super::super::command_write::record_committed();
    // The worker republishes from the durable move when this attempt runs out
    // of time or the original generation needs reconciliation.
    let _ = timeout_at(deadline, async {
        if check_binding {
            owner.root.remember_store_claim_operation(
                delivery, operation, receipt.account_id.clone(), request.fulfilment_unit_id.clone(),
            ).await.ok()?;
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

    committed_receipt(operation, request, &receipt)
}

pub(in crate::gameplay_transport) fn committed_receipt(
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
