//! Local earned currency never crosses the commercial Platform port.
use super::*;
pub(super) async fn purchase(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> Option<wire::StorePurchaseResult> {
    let request = wire::decode_purchase_request(payload).ok()?;
    if owner.host.store_purchases() != StorePurchaseMode::Enabled {
        let fence = admitted.item_fence?;
        let retained = owner
            .root
            .has_store_purchase_request(
                request.purchase_request_id,
                admitted.controller?.account_id,
                *fence.character_id.as_bytes(),
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?;
        if !retained {
            return Some(refusal(wire::StorePurchaseCode::PurchaseDisabled));
        }
    }
    let fence = gameplay_fence(owner, admitted).await?;
    let mut binding = wire::encode_purchase_request(&request).ok()?;
    binding.extend(admitted.world_id.as_bytes());
    let journal = PurchaseRequest {
        purchase_request_id: request.purchase_request_id,
        account_id: admitted.controller?.account_id,
        character_id: *fence.character_id.as_bytes(),
        binding,
    };
    purchase_recovery::journal(&journal, true);
    if request.currency == wire::cosmetic_tokens::CURRENCY
        && let Some(answer) = owner
            .root
            .read_store_purchase_answer(journal.clone())
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?
    {
        return wire::decode_purchase_result(&answer).ok();
    }
    let Some(catalogue) = catalogue_for_key(&request.offer_key) else {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    };
    let Some(offer) = catalogue.rules.offer(&request.offer_key) else {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    };
    if !wire::cosmetic_tokens::eligible(&offer.category) {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    }
    if request.currency != wire::cosmetic_tokens::CURRENCY
        || request.price != offer.price_coins
        || request.catalog_revision != catalogue.rules.revision()
    {
        return Some(refusal(wire::StorePurchaseCode::StaleQuote));
    }
    let Some(cosmetic) = crate::content::store_cosmetics::offer(&request.offer_key) else {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    };
    let native = owner.active_generation?.native_gameplay()?.cosmetics()?;
    if !crate::content::store_cosmetics::compatible(native, cosmetic) {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    }
    let write = owner.root.purchase_store_cosmetic_tokens(
        owner.character,
        owner.holder,
        fence,
        journal,
        request.offer_key,
        request.catalog_revision,
        native.clone(),
    );
    #[cfg(any(test, feature = "test-support"))]
    let result = if purchase_recovery::LOSE_TOKEN_COMMIT
        .try_with(|()| ())
        .is_ok()
    {
        crate::durability::with_commit_transport_loss(
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            write,
        )
        .await
    } else {
        write.await
    };
    #[cfg(not(any(test, feature = "test-support")))]
    let result = write.await;
    result.inspect_err(purchase_recovery::flag).ok()
}
