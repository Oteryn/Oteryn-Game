use super::catalogue::StoreService;
use super::*;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::store::{StoreDurabilityError, StoreServiceDelivery};
use crate::durability::task_board::TaskBoardCommit;
use crate::native_admission_source::store::OperationKind;

pub(super) async fn visible_xp_tier(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
) -> Option<i16> {
    if !catalogue.has_xp_boost() {
        return None;
    }
    let fence = look_fence(owner, admitted).await.ok()?;
    owner
        .root
        .read_store_xp_tier(owner.character, owner.holder, fence)
        .await
        .ok()?
}

pub(super) async fn reserve(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    fence: CurrentCharacterGameplayFence,
    request: PurchaseRequest,
    service: StoreService,
) -> Result<Option<PurchaseRequestState>, StoreDurabilityError> {
    if matches!(service, StoreService::WeeklyTaskExpansion)
        && owner.host.task_board_catalogue().is_none()
    {
        return Ok(None);
    }
    owner
        .root
        .reserve_store_service(owner.character, owner.holder, fence, request, service)
        .await
}

pub(super) async fn release(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    fence: CurrentCharacterGameplayFence,
    request: PurchaseRequest,
) -> Result<(), StoreDurabilityError> {
    owner
        .root
        .release_refused_store_service(owner.character, owner.holder, fence, request)
        .await
        .inspect_err(purchase_recovery::flag)
}

/// Finish a service that was bought under an older quote. The inner `None` is a request
/// without such a service, which takes the ordinary path. The outer `None` is an error:
/// the request may be paid, so it stays open and gets no other answer.
pub(super) async fn resume_old_quote(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    request: &wire::StorePurchaseRequest,
    command_id: u64,
) -> Option<Option<wire::StorePurchaseResult>> {
    if request.currency != "TIBIA_COIN" || request.price == 0 {
        return Some(None);
    }
    let Some(platform) = owner.host.store() else {
        return Some(None);
    };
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
    let journal = PurchaseRequest {
        purchase_request_id: request.purchase_request_id,
        account_id: account,
        character_id: *fence.character_id.as_bytes(),
        binding: binding.binding_digest().to_vec(),
    };
    let service = match owner
        .root
        .read_retained_store_service(owner.character, owner.holder, fence, journal.clone())
        .await
    {
        Ok(Some(service)) => service,
        // Services need a Channel. Other goods also finish in an Instance.
        Ok(None) | Err(StoreDurabilityError::AuthorityRejected) => return Some(None),
        Err(error) => {
            purchase_recovery::flag(&error);
            return None;
        }
    };
    purchase_recovery::journal(&journal, false);
    let world = *admitted.world_id.as_bytes();
    let currency = platform_currency(binding.currency).ok()?;
    let unit_kind = platform_unit(service, &binding)?.0;
    let bytes = match reserve(owner, fence, journal.clone(), service)
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()??
    {
        PurchaseRequestState::Answered(bytes) => bytes,
        PurchaseRequestState::Sent => {
            let answer = request_platform_purchase(
                owner, platform, &binding, &journal, world, currency, unit_kind,
            )
            .await?;
            retain_platform_answer(owner, &binding, &journal, &answer, fence)
                .await
                .ok()?
        }
    };
    let answer: RetainedAnswer = serde_json::from_slice(&bytes).ok()?;
    let code = answer.code()?;
    if code != wire::StorePurchaseCode::Accepted {
        release(owner, fence, journal).await.ok()?;
        return Some(Some(refusal(code)));
    }
    // A stored acceptance is a debit, also when this attempt did not send it.
    purchase_recovery::platform(&binding, &journal, world, currency, unit_kind);
    purchase_recovery::platform_sent();
    if unit_kind == service_session::UNIT_KIND {
        let ids = service_session::ids(&answer)?;
        return service_session::settle(owner, admitted, platform, &binding, ids)
            .await
            .map(Some);
    }
    let ids = prey_retry::delivery_ids(&answer)?;
    deliver(
        owner,
        platform,
        admitted,
        &binding,
        journal,
        service,
        (ids, command_id),
    )
    .await?;
    Some(Some(wire::StorePurchaseResult {
        code,
        order_id: Some(ids.0),
        operation_id: Some(ids.1),
    }))
}

/// The unit Platform issues for a service offer: Premium Time keeps its own unit, an
/// offer in the Platform catalogue of the bound revision gets that catalogue's unit, and
/// a pre-Platform revision keeps the ITEM grant keyed by the offer.
pub(super) fn platform_unit(
    service: StoreService,
    binding: &rules::PurchaseStoreOffer,
) -> Option<(&'static str, &str, &str)> {
    if matches!(service, StoreService::PremiumTime { .. }) {
        return Some(("PREMIUM_TIME", "oteryn.premium_time", "premium_time"));
    }
    let Some(unit) = super::platform_unit(&binding.catalog_revision, &binding.offer_key) else {
        return Some((
            "ITEM",
            "oteryn.store.item_grant",
            binding.offer_key.as_str(),
        ));
    };
    let kind = match unit["unit_kind"].as_str()? {
        "ITEM" => "ITEM",
        "COSMETIC" => "COSMETIC",
        "SERVICE" => "SERVICE",
        _ => return None,
    };
    Some((
        kind,
        unit["product_id"].as_str()?,
        unit["grant_key"].as_str()?,
    ))
}

pub(super) async fn deliver(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    binding: &rules::PurchaseStoreOffer,
    request: PurchaseRequest,
    service: StoreService,
    ((order_id, operation_id), command_id): (([u8; 16], [u8; 16]), u64),
) -> Option<()> {
    let intent = platform
        .lock()
        .await
        .read_intent(OperationKind::Deliver, &uuid_text(&operation_id))
        .await
        .ok()?;
    let (unit_kind, product, grant) = platform_unit(service, binding)?;
    if intent.quantity != Some(service.platform_quantity())
        || intent.unit_kind != unit_kind
        || intent.product_id != product
        || intent.product_version != "1"
        || intent.grant_key.as_deref() != Some(grant)
        || intent.grant_revision.as_deref() != Some("1")
        || intent.order_id.as_deref() != Some(uuid_text(&order_id).as_str())
        || intent.account_id != uuid_text(&request.account_id)
        || intent.offer_key.as_deref() != Some(binding.offer_key.as_str())
        || intent.catalog_revision.as_deref() != Some(binding.catalog_revision.as_str())
    {
        return None;
    }
    let identity = DeliveryIdentity {
        account_id: request.account_id,
        character_id: request.character_id,
        world_id: *admitted.world_id.as_bytes(),
        fulfilment_unit_id: intent.entitlement_id.clone(),
    };
    let delivery = StoreServiceDelivery {
        identity,
        request,
        operation_id,
        service,
    };
    if matches!(service, StoreService::WeeklyTaskExpansion) {
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
        let granted = grant_expansion(owner, admitted, command, delivery.clone()).await?;
        if granted.refusal.is_some() {
            return None;
        }
    }
    let fence = gameplay_fence(owner, admitted).await?;
    let receipt = owner
        .root
        .apply_store_service(owner.character, owner.holder, fence, delivery)
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?;
    publish(owner, platform, operation_id, &intent, &receipt).await
}

/// The Task Board grants the expansion and writes its delivery row in one transaction.
/// A repeat answers with the first grant.
pub(super) async fn grant_expansion(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command: CommandRef,
    delivery: StoreServiceDelivery,
) -> Option<TaskBoardCommit> {
    let catalogue = Arc::new(owner.host.task_board_catalogue()?);
    let character = admitted.item_fence?.character_id;
    let _guard = owner.revision_sequencer.acquire(character).await;
    let fence = gameplay_fence(owner, admitted).await?;
    owner
        .root
        .grant_store_task_board_expansion(
            owner.character,
            owner.holder,
            fence,
            command,
            delivery,
            catalogue,
        )
        .await
        .inspect_err(|error| {
            if let CharacterProgressionError::Unavailable(error)
            | CharacterProgressionError::TaskBoardReadFailed(error) = error
            {
                purchase_recovery::flag_durable(error);
            }
        })
        .ok()
}
