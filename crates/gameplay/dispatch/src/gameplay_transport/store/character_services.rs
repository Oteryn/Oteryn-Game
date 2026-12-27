//! Character services retain the confirmed customization in the Game purchase binding.
use super::{
    AdmittedSession, CATALOGUE, ComposedFreshAdmission, PREDECESSOR_CATALOGUES, RetainedAnswer,
    delivery_intent, gameplay_fence, platform_currency, platform_unit_kind, publish,
    request_platform_purchase, retain_platform_answer, rules, service_session, uuid_bytes, wire,
};
use crate::durability::store::{
    CHARACTER_SEX_CHANGE_OFFER, DeliveryIdentity, PurchaseRequest, PurchaseRequestState,
    StoreCharacterService, StoreCharacterServiceDelivery, StoreDurabilityError,
};

pub(super) fn visible(offer_key: &str, admitted: AdmittedSession) -> bool {
    offer_key != wire::CHARACTER_NAME_CHANGE_OFFER
        || admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_NAME_INPUT_V1)
}

pub(super) fn action(
    request: &wire::StorePurchaseRequest,
    admitted: AdmittedSession,
    hireling_customized: bool,
) -> Result<Option<StoreCharacterService>, wire::StorePurchaseCode> {
    let unavailable = wire::StorePurchaseCode::OfferUnavailable;
    match request.offer_key.as_str() {
        wire::CHARACTER_NAME_CHANGE_OFFER => {
            if hireling_customized || !visible(&request.offer_key, admitted) {
                return Err(unavailable);
            }
            request
                .requested_name
                .clone()
                .map(StoreCharacterService::Rename)
                .map(Some)
                .ok_or(unavailable)
        }
        CHARACTER_SEX_CHANGE_OFFER if !hireling_customized => {
            Ok(Some(StoreCharacterService::SexChange))
        }
        CHARACTER_SEX_CHANGE_OFFER => Err(unavailable),
        _ => Ok(None),
    }
}

pub(super) fn request_binding(quote: [u8; 32], action: &StoreCharacterService) -> Option<Vec<u8>> {
    action.purchase_binding(&quote)
}

/// Resume a confirmation from the journal before this controller starts taking input.
pub(in crate::gameplay_transport) async fn recover_at_login(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) {
    use super::super::{AdmissionRetryBudget, connection::AdmissionRefusal};

    if owner.store.is_none()
        || !admitted.item_fence.is_some_and(|fence| {
            matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Channel { .. }
            )
        })
    {
        return;
    }
    let budget = AdmissionRetryBudget::for_root(&admitted.game_session_id, owner.root);
    let _ = budget
        .retry_unavailable(async || {
            let (result, contended) =
                crate::durability::with_holder_contention(recover_pending(owner, admitted)).await;
            if result.is_none() && contended {
                return Err(AdmissionRefusal::Unavailable);
            }
            Ok(())
        })
        .await;
}

async fn recover_pending(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> Option<()> {
    let platform = owner.store.as_ref()?;
    let account = admitted.controller?.account_id;
    let fence = gameplay_fence(owner, admitted).await?;
    let Some((pending, action, state)) = owner
        .root
        .pending_store_character_service(owner.character, owner.holder, fence, account)
        .await
        .inspect_err(super::purchase_recovery::flag)
        .ok()?
    else {
        return Some(());
    };
    let key = match &action {
        StoreCharacterService::Rename(_) => wire::CHARACTER_NAME_CHANGE_OFFER,
        StoreCharacterService::SexChange => CHARACTER_SEX_CHANGE_OFFER,
    };
    let purchase_id = rules::PurchaseRequestId::from_bytes(pending.purchase_id).ok()?;
    let account_id = crate::domain::AccountId::from_bytes(account).ok()?;
    let (binding, journal) = CATALOGUE
        .iter()
        .chain(PREDECESSOR_CATALOGUES.iter().flatten())
        .find_map(|catalogue| {
            let quote =
                rules::build_quote(&catalogue.rules, key, &rules::CharacterStoreView::default())
                    .ok()?;
            let binding = rules::PurchaseStoreOffer::from_quote(
                purchase_id,
                account_id,
                fence.character_id,
                quote,
            );
            let journal = PurchaseRequest {
                purchase_request_id: pending.purchase_id,
                account_id: account,
                character_id: pending.character_id,
                binding: request_binding(binding.binding_digest(), &action)?,
            };
            (journal.binding_digest().as_slice() == pending.binding_digest)
                .then_some((binding, journal))
        })?;
    let bytes = match state {
        PurchaseRequestState::Answered(bytes) => bytes,
        PurchaseRequestState::Sent => {
            // Resolve the uncertain answer using the original confirmed request ID.
            let currency = platform_currency(binding.currency).ok()?;
            let unit_kind = platform_unit_kind(&binding.catalog_revision, key)?;
            let answer = request_platform_purchase(
                owner,
                platform,
                &binding,
                &journal,
                pending.world_id,
                currency,
                unit_kind,
            )
            .await?;
            retain_platform_answer(owner, &binding, &journal, &answer, Some(fence))
                .await
                .ok()?
        }
    };
    let answer: RetainedAnswer = serde_json::from_slice(&bytes).ok()?;
    if answer.code()? != wire::StorePurchaseCode::Accepted {
        return Some(());
    }
    if service_session::sold(&binding.catalog_revision, key) {
        let ids = service_session::ids(&answer)?;
        let result = service_session::settle(owner, admitted, platform, &binding, ids).await?;
        if result.code == wire::StorePurchaseCode::Accepted {
            retain_name(admitted, &action);
        }
    } else {
        fulfil(
            owner,
            admitted,
            &binding,
            journal,
            pending.world_id,
            &answer,
            &action,
        )
        .await?
        .ok()?;
    }
    Some(())
}

pub(super) async fn fulfil(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    binding: &rules::PurchaseStoreOffer,
    request: PurchaseRequest,
    world_id: [u8; 16],
    answer: &RetainedAnswer,
    action: &StoreCharacterService,
) -> Option<Result<(), wire::StorePurchaseCode>> {
    let platform = owner.store.as_ref()?;
    let [operation] = answer.operation_ids.as_slice() else {
        return None;
    };
    let operation_id = uuid_bytes(operation)?;
    if owner
        .root
        .read_store_character_service_receipt(
            owner.character,
            owner.holder,
            request.clone(),
            operation_id,
        )
        .await
        .inspect_err(super::purchase_recovery::flag)
        .ok()?
        .is_some()
    {
        return Some(Ok(()));
    }
    let intent = delivery_intent(owner, platform, binding, operation).await?;
    if intent.order_id != answer.order_id
        || intent.unit_kind != "COSMETIC"
        || intent.product_id != "oteryn.store.character_service"
        || intent.product_version != "1"
        || intent.grant_key.as_deref() != Some(binding.offer_key.as_str())
        || intent.grant_revision.as_deref() != Some("1")
    {
        return None;
    }
    let plan = StoreCharacterServiceDelivery {
        identity: DeliveryIdentity {
            account_id: request.account_id,
            character_id: request.character_id,
            world_id,
            fulfilment_unit_id: intent.entitlement_id.clone(),
        },
        request,
        operation_id,
    };
    let fence = gameplay_fence(owner, admitted).await?;
    let receipt = match owner
        .root
        .apply_store_character_service(owner.character, owner.holder, plan, fence)
        .await
    {
        Ok(receipt) => receipt,
        Err(StoreDurabilityError::CharacterServiceRefused(_)) => {
            return Some(Err(wire::StorePurchaseCode::OfferUnavailable));
        }
        Err(error) => {
            super::purchase_recovery::flag(&error);
            return None;
        }
    };
    retain_name(admitted, action);
    publish(owner, platform, operation_id, &intent, &receipt).await?;
    Some(Ok(()))
}

/// A join that is still being answered shows the new name.
fn retain_name(admitted: AdmittedSession, action: &StoreCharacterService) {
    if let StoreCharacterService::Rename(name) = action
        && let Some(actor) = admitted.runtime_actor
        && let Ok(name) = oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(name)
    {
        super::super::connection::join_recovery::retain_join_name(actor, name);
    }
}
