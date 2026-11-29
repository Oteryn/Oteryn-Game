//! Resume only a durably reserved Prey purchase across catalogue retunes or disablement.
//! The caller's old quote is never authority by itself: every byte must match its journal.
use super::*;

pub(super) const OFFER_KEY: &str = "store:prey-list-expansion";

pub(super) enum Resume {
    Fresh,
    Completed(wire::StorePurchaseResult),
}

pub(super) async fn resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    request: &wire::StorePurchaseRequest,
    budget: &AdmissionRetryBudget<'_>,
    replay_only: bool,
) -> Result<Resume, PurchaseError> {
    if request.offer_key != OFFER_KEY || request.currency != "TIBIA_COIN" || request.price == 0 {
        return Err(PurchaseError::Rejected);
    }
    let fence = retry_store_step(budget, async || purchase_fence(owner, admitted).await).await?;
    let account = admitted.controller.ok_or(PurchaseError::Rejected)?.account_id;
    let binding = rules::PurchaseStoreOffer {
        purchase_request_id: rules::PurchaseRequestId::from_bytes(request.purchase_request_id).map_err(|_| PurchaseError::Rejected)?,
        account_id: crate::domain::AccountId::from_bytes(account).map_err(|_| PurchaseError::Rejected)?,
        character_id: fence.character_id,
        offer_key: request.offer_key.clone(),
        catalog_revision: request.catalog_revision.clone(),
        price: request.price,
        currency: rules::CurrencyKind::TibiaCoin,
    };
    let journal = PurchaseRequest {
        purchase_request_id: request.purchase_request_id,
        account_id: account,
        character_id: *fence.character_id.as_bytes(),
        binding: binding.binding_digest().to_vec(),
    };
    let Some(retained) = retry_store_step(budget, async || owner.root.read_prey_expansion_purchase(
        owner.character, owner.holder, fence, journal.clone(),
    ).await).await? else {
        // A bare journal without the original reservation cannot already have debited
        // this permanent offer. Restore mode must not create that missing reservation.
        return Ok(if owner.store_purchases == StorePurchaseMode::DisabledRestoredBackup {
            Resume::Completed(refusal(wire::StorePurchaseCode::PurchaseDisabled))
        } else { Resume::Fresh });
    };
    let saved = match retained {
        PurchaseRequestState::Answered(answer) => answer,
        PurchaseRequestState::Sent if replay_only => return Err(PurchaseError::Rejected),
        PurchaseRequestState::Sent => {
            // The first answer may have been lost after Platform debited the purchase.
            // Reconcile its original request id and immutable quote, never create a new id.
            let unit_kind = platform_unit_kind(&request.catalog_revision, OFFER_KEY).ok_or(PurchaseError::Rejected)?;
            let answer = purchase_answer(platform.lock().await.purchase(&PurchaseStoreOffer {
                purchase_request_id: uuid_text(&request.purchase_request_id),
                account_id: uuid_text(&account),
                character_id: uuid_text(fence.character_id.as_bytes()),
                offer_key: binding.offer_key.clone(),
                catalog_revision: binding.catalog_revision.clone(),
                unit_price: binding.price.to_string(),
                world_id: uuid_text(admitted.world_id.as_bytes()),
                quantity: 1,
                currency: "COINS".into(),
            }, unit_kind).await).ok_or(PurchaseError::Rejected)?;
            let bytes = serde_json::to_vec(&RetainedAnswer::of(&answer)).map_err(|_| PurchaseError::Rejected)?;
            PendingAnswer { journal: journal.clone(), bytes, history: None }.retain(owner, budget).await?
        }
    };
    let answer: RetainedAnswer = serde_json::from_slice(&saved).map_err(|_| PurchaseError::Rejected)?;
    let code = answer.code().ok_or(PurchaseError::Rejected)?;
    if code != wire::StorePurchaseCode::Accepted {
        let released = owner.root.release_refused_prey_expansion_purchase(owner.character, journal).await;
        return retained_after_delivery(released.map_err(Into::into), refusal(code)).map(Resume::Completed);
    }
    let (order_id, operation_id) = delivery_ids(&answer).ok_or(PurchaseError::Rejected)?;
    let delivered = deliver(owner, platform, admitted, &binding, &answer.operation_ids[0]).await;
    retained_after_delivery(delivered, wire::StorePurchaseResult {
        code,
        order_id: Some(order_id),
        operation_id: Some(operation_id),
    }).map(Resume::Completed)
}

/// The permanent offer has one entitlement effect, so its accepted order has one operation.
pub(super) fn delivery_ids(answer: &RetainedAnswer) -> Option<([u8; 16], [u8; 16])> {
    let [operation] = answer.operation_ids.as_slice() else { return None; };
    let canonical = |text: &str| {
        let bytes = uuid_bytes(text)?;
        (bytes[6] >> 4 == 7 && bytes[8] & 0xc0 == 0x80 && uuid_text(&bytes) == text).then_some(bytes)
    };
    Some((canonical(answer.order_id.as_deref()?)?, canonical(operation)?))
}

async fn deliver(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    binding: &rules::PurchaseStoreOffer,
    operation: &str,
) -> Result<(), PurchaseError> {
    let operation_id = uuid_bytes(operation).ok_or(PurchaseError::Rejected)?;
    if owner.root.has_store_restore_conflict(operation_id).await? {
        return Err(PurchaseError::Rejected);
    }
    let intent = platform.lock().await.read_intent(crate::native_admission_source::store::OperationKind::Deliver, operation).await.map_err(delivery_intent_error)?;
    let account_id = *binding.account_id.as_bytes();
    let world_id = *admitted.world_id.as_bytes();
    if intent.quantity != Some(1)
        || intent.operation_id != operation
        || intent.account_id != uuid_text(&account_id)
        || intent.offer_key.as_deref() != Some(OFFER_KEY)
        || intent.offer_key.as_deref() != Some(binding.offer_key.as_str())
        || intent.catalog_revision.as_deref() != Some(binding.catalog_revision.as_str())
    {
        return Err(PurchaseError::Rejected);
    }
    // The retained reservation already fixes this product's permanent effect. Consulting
    // a newer catalogue here would strand an accepted old operation or change its effect.
    let receipt = owner.try_deliver_prey_expansion(admitted, crate::durability::prey::PreyStoreDelivery {
        operation_id, account_id, world_id, fulfilment_unit_id: intent.entitlement_id.clone(),
    }).await?;
    publish(owner, platform, operation_id, &intent, &receipt).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prey_delivery_validates_one_complete_operation_before_any_effect() {
        let order = "01010101-0101-7101-8101-010101010101";
        let operation = "02020202-0202-7202-8202-020202020202";
        let answer = RetainedAnswer {
            result: "ACCEPTED".into(), order_id: Some(order.into()), operation_ids: vec![operation.into()],
        };
        assert!(delivery_ids(&answer).is_some());
        for field in 0..7 {
            let mut invalid = answer.clone();
            match field {
                0 => invalid.order_id = None,
                1 => invalid.order_id = Some("invalid-order".into()),
                2 => invalid.operation_ids.clear(),
                3 => invalid.operation_ids.push(operation.into()),
                4 => invalid.operation_ids[0] = "invalid-operation".into(),
                5 => invalid.order_id = Some("01010101-0101-4101-8101-010101010101".into()),
                _ => invalid.operation_ids[0] = "02020202-0202-7202-0202-020202020202".into(),
            }
            assert!(delivery_ids(&invalid).is_none());
        }
    }
}
