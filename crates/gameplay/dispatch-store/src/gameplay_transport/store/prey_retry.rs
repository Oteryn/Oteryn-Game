//! Resume durably reserved Prey purchases after restart, catalogue retune or disablement.
//! Every replay must match the original journal binding.
use super::*;

const PERMANENT_SLOT: &str = "store:permanent-prey-slot";
const LIST_EXPANSION: &str = "store:prey-list-expansion";

pub(super) async fn recover_on_open(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
) {
    if let Some(platform) = owner.host.store() {
        for (offer, product) in [
            (PERMANENT_SLOT, PreyStoreProduct::PermanentSlot),
            (LIST_EXPANSION, PreyStoreProduct::ListExpansion),
        ] {
            let _ = recover_pending(owner, platform, admitted, offer, product, None).await;
        }
    }
}

async fn recover_pending(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    offer: &str,
    product: PreyStoreProduct,
    retry: Option<PurchaseRequest>,
) -> Option<Resume> {
    let account = admitted.controller?.account_id;
    let character = admitted.item_fence?.character_id;
    let world = *admitted.world_id.as_bytes();
    let linked = match &retry {
        Some(retry) => owner
            .root
            .read_store_purchase_retry(retry.clone())
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?,
        None => None,
    };
    // A linked replacement ID keeps the World it was linked in; a World transfer
    // does not move it. The original's retained state is checked below in this World.
    let relink = linked.is_none();
    let pending = match linked {
        Some(purchase) => Some(purchase),
        None => owner
            .root
            .pending_prey_store_purchase(
                account,
                *character.as_bytes(),
                world,
                product,
                retry.is_none(),
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?,
    };
    let Some(pending) = pending else {
        return Some(Resume::Fresh);
    };
    if pending.character_id != *character.as_bytes() || (relink && pending.world_id != world) {
        return None;
    }

    // Opening the Store waited for no save, but this purchase writes.
    if retry.is_none() && owner.host.stored_items_behind(&admitted.item_fence?).await {
        return None;
    }

    // Reconstruct the confirmed quote from server-owned catalogues. The current
    // client may have neither the original request ID nor the retired quote.
    let id = rules::PurchaseRequestId::from_bytes(pending.purchase_id).ok()?;
    let account_id = crate::domain::AccountId::from_bytes(account).ok()?;
    let Some((binding, journal)) = CATALOGUE
        .iter()
        .chain(PREDECESSOR_CATALOGUES.iter().flatten())
        .find_map(|catalogue| {
            let quote = rules::build_quote(
                &catalogue.rules,
                offer,
                &rules::CharacterStoreView::default(),
            )
            .ok()?;
            let binding = rules::PurchaseStoreOffer::from_quote(id, account_id, character, quote);
            let journal = journal_for(&binding);
            (pending.binding_digest == journal.binding_digest()).then_some((binding, journal))
        })
    else {
        return Some(Resume::Fresh);
    };
    let fence = gameplay_fence(owner, admitted).await?;
    let Some(state) = owner
        .root
        .read_prey_store_purchase(
            owner.character,
            owner.holder,
            fence,
            journal.clone(),
            product,
        )
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?
    else {
        return Some(Resume::Fresh);
    };
    // Preserve the same outcome if the reply to this replacement ID is also lost.
    if let Some(retry) = retry.filter(|_| relink) {
        purchase_recovery::journal(&retry, false);
        owner
            .root
            .record_store_purchase_retry(
                owner.character,
                owner.holder,
                fence,
                retry,
                pending.purchase_id,
                world,
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?;
    }
    finish(
        owner, platform, admitted, &binding, journal, fence, product, state,
    )
    .await
}

pub(super) fn product(offer_key: &str) -> Option<PreyStoreProduct> {
    match offer_key {
        PERMANENT_SLOT => Some(PreyStoreProduct::PermanentSlot),
        LIST_EXPANSION => Some(PreyStoreProduct::ListExpansion),
        _ => None,
    }
}

pub(super) enum Resume {
    Fresh,
    Completed(wire::StorePurchaseResult),
}

pub(super) async fn resume(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    request: &wire::StorePurchaseRequest,
    product: PreyStoreProduct,
) -> Option<Resume> {
    if request.currency != "TIBIA_COIN" || request.price == 0 {
        return None;
    }
    let fence = gameplay_fence(owner, admitted).await?;
    let account = admitted.controller?.account_id;
    let binding = rules::PurchaseStoreOffer {
        purchase_request_id: rules::PurchaseRequestId::from_bytes(request.purchase_request_id)
            .ok()?,
        account_id: crate::domain::AccountId::from_bytes(account).ok()?,
        character_id: fence.character_id,
        offer_key: request.offer_key.clone(),
        catalog_revision: request.catalog_revision.clone(),
        price: request.price,
        currency: rules::CurrencyKind::TibiaCoin,
    };
    let journal = journal_for(&binding);
    let Some(retained) = owner
        .root
        .read_prey_store_purchase(
            owner.character,
            owner.holder,
            fence,
            journal.clone(),
            product,
        )
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?
    else {
        // A bare journal without a reservation is never enough to debit after restore.
        let recovered = recover_pending(
            owner,
            platform,
            admitted,
            &request.offer_key,
            product,
            Some(journal),
        )
        .await?;
        return Some(
            if matches!(recovered, Resume::Fresh)
                && owner.host.store_purchases() == StorePurchaseMode::DisabledRestoredBackup
            {
                Resume::Completed(refusal(wire::StorePurchaseCode::PurchaseDisabled))
            } else {
                recovered
            },
        );
    };
    finish(
        owner, platform, admitted, &binding, journal, fence, product, retained,
    )
    .await
}

fn journal_for(binding: &rules::PurchaseStoreOffer) -> PurchaseRequest {
    PurchaseRequest {
        purchase_request_id: *binding.purchase_request_id.as_bytes(),
        account_id: *binding.account_id.as_bytes(),
        character_id: *binding.character_id.as_bytes(),
        binding: binding.binding_digest().into(),
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the recovery owner passes its exact journal, fence and product"
)]
async fn finish(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    binding: &rules::PurchaseStoreOffer,
    journal: PurchaseRequest,
    fence: CurrentCharacterGameplayFence,
    product: PreyStoreProduct,
    retained: PurchaseRequestState,
) -> Option<Resume> {
    purchase_recovery::journal(&journal, false);
    let saved = match retained {
        PurchaseRequestState::Answered(answer) => answer,
        PurchaseRequestState::Sent => {
            // The first answer may have been lost after Platform debited the purchase.
            // Reconcile its original request id and immutable quote, never create a new id.
            let unit_kind = platform_unit_kind(&binding.catalog_revision, &binding.offer_key)?;
            let answer = request_platform_purchase(
                owner,
                platform,
                binding,
                &journal,
                *admitted.world_id.as_bytes(),
                "COINS",
                unit_kind,
            )
            .await?;
            retain_platform_answer(owner, binding, &journal, &answer, Some(fence))
                .await
                .ok()?
        }
    };
    let answer: RetainedAnswer = serde_json::from_slice(&saved).ok()?;
    let code = answer.code()?;
    if code != wire::StorePurchaseCode::Accepted {
        owner
            .root
            .release_refused_prey_store_purchase(
                owner.character,
                owner.holder,
                fence,
                journal,
                product,
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?;
        return Some(Resume::Completed(refusal(code)));
    }
    purchase_recovery::platform(
        binding,
        &journal,
        *admitted.world_id.as_bytes(),
        "COINS",
        platform_unit_kind(&binding.catalog_revision, &binding.offer_key)?,
    );
    purchase_recovery::platform_sent();
    if service_session::sold(&binding.catalog_revision, &binding.offer_key) {
        let ids = service_session::ids(&answer)?;
        return service_session::settle(owner, admitted, platform, binding, ids)
            .await
            .map(Resume::Completed);
    }
    let (order_id, operation_id) = delivery_ids(&answer)?;
    deliver(
        owner,
        platform,
        admitted,
        binding,
        &answer.operation_ids[0],
        product,
    )
    .await?;
    Some(Resume::Completed(wire::StorePurchaseResult {
        code,
        order_id: Some(order_id),
        operation_id: Some(operation_id),
    }))
}

/// The permanent offer has one entitlement effect, so its accepted order has one operation.
pub(super) fn delivery_ids(answer: &RetainedAnswer) -> Option<([u8; 16], [u8; 16])> {
    let [operation] = answer.operation_ids.as_slice() else {
        return None;
    };
    let canonical = |text: &str| {
        let bytes = uuid_bytes(text)?;
        (bytes[6] >> 4 == 7 && bytes[8] & 0xc0 == 0x80 && uuid_text(&bytes) == text)
            .then_some(bytes)
    };
    Some((
        canonical(answer.order_id.as_deref()?)?,
        canonical(operation)?,
    ))
}

pub(super) async fn deliver(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    binding: &rules::PurchaseStoreOffer,
    operation: &str,
    product: PreyStoreProduct,
) -> Option<()> {
    let operation_id = uuid_bytes(operation)?;
    if super::retained_delivery(owner, binding, operation, *admitted.world_id.as_bytes()).await? {
        return Some(());
    }
    let intent = platform
        .lock()
        .await
        .read_intent(
            crate::native_admission_source::store::OperationKind::Deliver,
            operation,
        )
        .await
        .ok()?;
    let account_id = *binding.account_id.as_bytes();
    let world_id = *admitted.world_id.as_bytes();
    if intent.quantity != Some(1)
        || intent.operation_id != operation
        || intent.account_id != uuid_text(&account_id)
        || intent.offer_key.as_deref() != Some(binding.offer_key.as_str())
        || intent.catalog_revision.as_deref() != Some(binding.catalog_revision.as_str())
        || (product == PreyStoreProduct::PermanentSlot
            && (intent.unit_kind != "COSMETIC"
                || intent.grant_key.as_deref() != Some(product.entitlement())))
    {
        return None;
    }
    // The retained reservation already fixes this product's permanent effect. Consulting
    // a newer catalogue here would strand an accepted old operation or change its effect.
    let slot_purchase = (product == PreyStoreProduct::PermanentSlot)
        .then_some(*binding.purchase_request_id.as_bytes());
    let receipt = owner
        .host
        .deliver_prey_store(
            admitted,
            crate::durability::prey::PreyStoreDelivery {
                operation_id,
                account_id,
                world_id,
                fulfilment_unit_id: intent.entitlement_id.clone(),
            },
            slot_purchase,
        )
        .await?;
    publish(owner, platform, operation_id, &intent, &receipt).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prey_delivery_validates_one_complete_operation_before_any_effect() {
        let order = "01010101-0101-7101-8101-010101010101";
        let operation = "02020202-0202-7202-8202-020202020202";
        let answer = RetainedAnswer {
            result: "ACCEPTED".into(),
            order_id: Some(order.into()),
            operation_ids: vec![operation.into()],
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
