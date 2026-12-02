//! Character services retain the confirmed customization in the Game purchase binding.
use super::{
    AdmittedSession, ComposedFreshAdmission, RetainedAnswer, StorePlatform, delivery_intent,
    gameplay_fence, publish, rules, uuid_bytes, wire,
};
use crate::durability::store::{
    CHARACTER_SEX_CHANGE_OFFER, DeliveryIdentity, PurchaseRequest, StoreCharacterService,
    StoreCharacterServiceDelivery, StoreDurabilityError,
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
    let mut binding = b"oteryn:store:character-service:v1\0".to_vec();
    binding.extend(quote);
    binding.extend(serde_json::to_vec(action).ok()?);
    Some(binding)
}

pub(super) async fn fulfil(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    binding: &rules::PurchaseStoreOffer,
    request: PurchaseRequest,
    world_id: [u8; 16],
    answer: &RetainedAnswer,
) -> Option<Result<(), wire::StorePurchaseCode>> {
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
        Err(_) => return None,
    };
    publish(owner, platform, operation_id, &intent, &receipt).await?;
    Some(Ok(()))
}
