//! What the buyer's session does with a paid Store service: it decides the unit
//! and tells the player that it was applied, refused or is still being processed.
use super::{
    AdmittedSession, ComposedFreshAdmission, RuntimeCatalogue, StorePlatform, character_services,
    gameplay_fence, hireling, platform_unit_kind, purchase_recovery, refusal, rules,
    service_worker, services, uuid_bytes, uuid_text, wire,
};
use crate::durability::store::{
    DeliveryIdentity, ExperienceRedemption, PurchaseRequest, StoreService, StoreServiceDelivery,
    StoreServiceOperation, StoreServiceOutcome, StoreServicePresence, StoreServicePurchase,
};
use crate::foundation::{CommandId, CommandRef};
use crate::native_admission_source::store::{
    OperationKind, ProtocolError,
    service::{ServiceCode, ServiceIntent, ServiceRequest},
};
use service_worker::Unsettled;
use std::sync::Arc;

pub(super) const UNIT_KIND: &str = "SERVICE";

/// Whether a catalogue revision sells this offer as a service.
pub(super) fn sold(revision: &str, offer_key: &str) -> bool {
    platform_unit_kind(revision, offer_key) == Some(UNIT_KIND)
}

fn reason(code: ServiceCode) -> wire::StoreRefusalReason {
    match code {
        ServiceCode::NameUnavailable => wire::StoreRefusalReason::NameUnavailable,
        ServiceCode::AlreadyOwned => wire::StoreRefusalReason::AlreadyOwned,
        ServiceCode::LimitReached => wire::StoreRefusalReason::LimitReached,
        ServiceCode::TargetIneligible | ServiceCode::AccountNotFound => {
            wire::StoreRefusalReason::TargetIneligible
        }
        ServiceCode::LineRevoked => wire::StoreRefusalReason::Refunded,
        ServiceCode::Ok
        | ServiceCode::LineAlreadyClaimed
        | ServiceCode::GrantUnknown
        | ServiceCode::IntentInvalid
        | ServiceCode::OperationConflict
        | ServiceCode::Unsupported => wire::StoreRefusalReason::Other,
    }
}

/// The answer to a decided purchase. `None` leaves the command as "being processed":
/// Platform refunds a refusal only when it accepts the receipt.
fn answer(outcome: StoreServiceOutcome) -> Option<wire::StorePurchaseResult> {
    match outcome.code {
        ServiceCode::Ok => Some(wire::StorePurchaseResult {
            code: wire::StorePurchaseCode::Accepted,
            order_id: Some(outcome.order_id),
            operation_id: Some(outcome.operation_id),
        }),
        // It needs an operator, and Platform returns no coins.
        ServiceCode::OperationConflict => processing(),
        code if outcome.published => {
            purchase_recovery::refused(reason(code));
            Some(refusal(wire::StorePurchaseCode::OfferUnavailable))
        }
        _ => processing(),
    }
}

fn processing<T>() -> Option<T> {
    purchase_recovery::processing();
    None
}

fn unsettled<T>(subject: &str, reason: Unsettled) -> Option<T> {
    if let Unsettled::Alarm(reason) = reason {
        service_worker::alarm(subject, reason);
    }
    processing()
}

/// Keep the reservation of a purchase that Platform answered with a conflict, and do
/// not send it again: the stored answer may be ACCEPTED.
pub(super) fn conflict<T>(purchase: [u8; 16]) -> Option<T> {
    unsettled(&uuid_text(&purchase), service_worker::conflict(purchase))
}

pub(super) fn in_conflict(unit_kind: &str, purchase: &[u8; 16]) -> bool {
    let kept = unit_kind == UNIT_KIND && service_worker::in_conflict(purchase);
    if kept {
        purchase_recovery::processing();
    }
    kept
}

/// What the journal keeps for this request. `None` is a customization that does not
/// fit the offer.
fn requested_binding(
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    (account, character): ([u8; 16], [u8; 16]),
    request: &wire::StorePurchaseRequest,
    customization: Option<&wire::StoreHirelingCustomization>,
) -> Option<Vec<u8>> {
    let quote = service_worker::bought(
        request.purchase_request_id,
        account,
        character,
        &request.catalog_revision,
        &request.offer_key,
        request.price,
    )?
    .binding_digest();
    if let Some(action) =
        character_services::action(request, admitted, customization.is_some()).ok()?
    {
        return character_services::request_binding(quote, &action);
    }
    let action = match (catalogue.hireling(&request.offer_key), customization) {
        (Some(offer), customization) => Some(hireling::action(offer, customization)?),
        (None, None) => None,
        (None, Some(_)) => return None,
    };
    hireling::request_binding(quote, action.as_ref())
}

/// The answer to a repeated request. The same purchase with another name or hireling
/// is no repetition: the reservation refuses it.
pub(super) async fn repeated(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    request: &wire::StorePurchaseRequest,
    customization: Option<&wire::StoreHirelingCustomization>,
) -> Option<Option<wire::StorePurchaseResult>> {
    let account = admitted.controller?.account_id;
    let character = *admitted.item_fence?.character_id.as_bytes();
    let buyer = (account, character);
    match requested_binding(admitted, catalogue, buyer, request, customization) {
        Some(binding) => decided(owner, account, character, request, Some(binding)).await,
        None => Some(None),
    }
}

/// The answer to a purchase that this store has already decided. A refusal released
/// the reservation, so only its stored decision can answer the same request again.
/// Without a binding the caller has already compared the journal.
async fn decided(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    account: [u8; 16],
    character: [u8; 16],
    request: &wire::StorePurchaseRequest,
    binding: Option<Vec<u8>>,
) -> Option<Option<wire::StorePurchaseResult>> {
    if request.currency != "TIBIA_COIN" || !sold(&request.catalog_revision, &request.offer_key) {
        return Some(None);
    }
    let outcome = owner
        .root
        .read_store_service_outcome(&StoreServicePurchase {
            purchase_id: request.purchase_request_id,
            account_id: account,
            character_id: character,
            offer_key: request.offer_key.clone(),
            catalog_revision: request.catalog_revision.clone(),
            price: request.price,
            binding,
        })
        .await
        .inspect_err(purchase_recovery::flag_durable)
        .ok()?;
    match outcome {
        Some(outcome) => answer(outcome).map(Some),
        None => Some(None),
    }
}

/// Decide an accepted purchase in the session of its buyer. What this session cannot
/// settle is left to the worker.
pub(super) async fn settle(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    platform: &StorePlatform,
    binding: &rules::PurchaseStoreOffer,
    (order_id, operation_id): ([u8; 16], [u8; 16]),
) -> Option<wire::StorePurchaseResult> {
    let request = wire::StorePurchaseRequest {
        purchase_request_id: *binding.purchase_request_id.as_bytes(),
        offer_key: binding.offer_key.clone(),
        catalog_revision: binding.catalog_revision.clone(),
        price: binding.price,
        currency: super::currency_text(binding.currency).into(),
        requested_name: None,
    };
    let account = *binding.account_id.as_bytes();
    let character = *binding.character_id.as_bytes();
    if let Some(result) = decided(owner, account, character, &request, None).await? {
        first_prey_list(owner, admitted, &binding.offer_key, &result).await;
        return Some(result);
    }
    let operation = uuid_text(&operation_id);
    let (source, read) = {
        let mut client = platform.lock().await;
        let read = client
            .read_service(OperationKind::Deliver, &operation)
            .await;
        (client.source_authority().to_owned(), read)
    };
    let mut outcome = StoreServiceOutcome {
        order_id,
        operation_id,
        code: ServiceCode::LineRevoked,
        published: true,
    };
    let intent = match read {
        Ok(Some(intent)) => intent,
        Ok(None) => return unsettled(&operation, Unsettled::Alarm("INTENT_KIND_UNEXPECTED")),
        Err(ProtocolError::Refunded) => {
            let kind = StoreServiceOperation::Deliver;
            return match service_worker::close(owner.root, owner.character, kind, &operation).await
            {
                Ok(()) => answer(outcome),
                Err(reason) => unsettled(&operation, reason),
            };
        }
        Err(error) => return unsettled(&operation, service_worker::unread(error)),
    };
    // The decision reads what this grant left. A grant that failed leaves it open.
    if let ServiceRequest::Deliver(delivery) = intent.request()
        && delivery.grant_key == service_worker::WEEKLY_TASK_EXPANSION
    {
        let delivery = expansion(admitted, binding, operation_id, &intent)?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1).ok()?);
        let command = super::unit_command(command, &operation_id)?;
        services::grant_expansion(owner, admitted, command, delivery).await;
    }
    let decision = match decide(owner, admitted, &source, &intent).await? {
        Ok(decision) => decision,
        Err(reason) => return unsettled(&operation, reason),
    };
    let published = {
        let mut client = platform.lock().await;
        service_worker::publish(
            owner.root,
            owner.character,
            &mut client,
            &operation,
            &decision.receipt,
        )
        .await
    };
    if let Err(Unsettled::Alarm(reason)) = published {
        service_worker::alarm(&operation, reason);
    }
    outcome.code = decision.code;
    outcome.published = published.is_ok();
    let result = answer(outcome)?;
    first_prey_list(owner, admitted, &binding.offer_key, &result).await;
    Some(result)
}

/// The accepted purchase as a delivery. Its reservation proves the offer and the buyer.
fn expansion(
    admitted: AdmittedSession,
    binding: &rules::PurchaseStoreOffer,
    operation_id: [u8; 16],
    intent: &ServiceIntent,
) -> Option<StoreServiceDelivery> {
    let (account_id, character_id) = (
        *binding.account_id.as_bytes(),
        *binding.character_id.as_bytes(),
    );
    Some(StoreServiceDelivery {
        identity: DeliveryIdentity {
            account_id: uuid_bytes(intent.account_id()).filter(|account| *account == account_id)?,
            character_id,
            world_id: *admitted.world_id.as_bytes(),
            fulfilment_unit_id: intent.entitlement_id().to_owned(),
        },
        request: PurchaseRequest {
            purchase_request_id: *binding.purchase_request_id.as_bytes(),
            account_id,
            character_id,
            binding: binding.binding_digest().to_vec(),
        },
        operation_id,
        service: StoreService::WeeklyTaskExpansion,
    })
}

/// A new permanent Prey slot gets its first list now instead of at the next login,
/// also when the worker unlocked it. A slot that has a list keeps it.
pub(super) async fn first_prey_list(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    offer_key: &str,
    result: &wire::StorePurchaseResult,
) {
    if result.code == wire::StorePurchaseCode::Accepted
        && super::prey_retry::product(offer_key)
            == Some(crate::durability::store::PreyStoreProduct::PermanentSlot)
    {
        let _ = owner.admit_prey_with_budget(admitted, None).await;
    }
}

async fn decide(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    source: &str,
    intent: &ServiceIntent,
) -> Option<Result<crate::durability::store::StoreServiceDecision, Unsettled>> {
    let character = admitted.item_fence?.character_id;
    // An unbound session leaves a Death Redemption open.
    let redemption = owner
        .progression_binding(admitted.game_session_id)
        .map(|binding| -> Arc<dyn ExperienceRedemption> { Arc::new(binding.policy.clone()) });
    let _guard = owner.revision_sequencer.acquire(character).await;
    let presence = StoreServicePresence::Session {
        node: owner.holder.clone(),
        fence: gameplay_fence(owner, admitted).await?,
    };
    let decision = service_worker::decide(
        owner.root,
        owner.character,
        source,
        intent,
        presence,
        redemption,
    )
    .await;
    if let (Ok(decided), ServiceRequest::Deliver(delivery)) = (&decision, intent.request())
        && decided.code == ServiceCode::Ok
        && delivery.grant_key == service_worker::DEATH_REDEMPTION
    {
        owner.states.level_refresh.mark([character]);
    }
    Some(decision)
}

/// The order and the operation of an accepted answer.
pub(super) fn ids(answer: &super::RetainedAnswer) -> Option<([u8; 16], [u8; 16])> {
    let [operation] = answer.operation_ids.as_slice() else {
        return None;
    };
    Some((
        uuid_bytes(answer.order_id.as_deref()?)?,
        uuid_bytes(operation)?,
    ))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::gameplay_transport::store::{
        PLATFORM_OFFERS, PLATFORM_PREDECESSORS, active_catalogue_revision, load_active_catalogue,
    };

    fn outcome(code: ServiceCode, published: bool) -> StoreServiceOutcome {
        StoreServiceOutcome {
            order_id: [1; 16],
            operation_id: [2; 16],
            code,
            published,
        }
    }

    #[test]
    fn a_refusal_is_told_only_after_platform_accepted_it() {
        for code in ServiceCode::ALL {
            let told = answer(outcome(code, true)).map(|result| result.code);
            let open = answer(outcome(code, false)).map(|result| result.code);
            match code {
                ServiceCode::Ok => {
                    assert_eq!(told, Some(wire::StorePurchaseCode::Accepted));
                    assert_eq!(open, told);
                }
                ServiceCode::OperationConflict => assert_eq!((told, open), (None, None)),
                _ => {
                    assert_eq!(told, Some(wire::StorePurchaseCode::OfferUnavailable));
                    assert_eq!(open, None);
                }
            }
        }
    }

    #[test]
    fn a_service_catalogue_keeps_its_kind_and_sells_prey_once() -> Result<(), &'static str> {
        let revision = active_catalogue_revision();
        let document = PLATFORM_OFFERS.as_ref().ok_or("active catalogue")?;
        // Orders under the last catalogue that sold them as COSMETIC stay COSMETIC.
        let (cosmetic, _) = PLATFORM_PREDECESSORS
            .iter()
            .rfind(|(old, _)| platform_unit_kind(old, "store:prey-wildcards-5") == Some("COSMETIC"))
            .ok_or("predecessor")?;
        for (key, service, prey) in [
            ("store:character-name-change", true, false),
            ("store:prey-wildcards-5", true, true),
            ("store:prey-wildcards-20", true, true),
            ("store:permanent-prey-slot", true, true),
            ("store:charm-expansion", true, false),
        ] {
            assert_eq!(sold(revision, key), service, "{key}");
            assert_eq!(service_worker::prey_service(revision, key), prey, "{key}");
            assert_eq!(platform_unit_kind(cosmetic, key), Some("COSMETIC"), "{key}");
            assert!(!service_worker::prey_service(cosmetic, key), "{key}");
        }
        // An unfinished order of a replaced service catalogue keeps its quote.
        let old = RuntimeCatalogue::from_platform(document, revision).ok_or("predecessor")?;
        for key in [
            "store:blessing:the_spark_of_the_phoenix",
            "store:character-name-change",
            "store:permanent-prey-slot",
        ] {
            assert!(old.rules.offer(key).is_some(), "{key}");
        }
        let wildcards = load_active_catalogue(super::super::ITEM_CATALOGUE_JSON)
            .and_then(|catalogue| catalogue.service("store:prey-wildcards-5"))
            .ok_or("wildcards")?;
        let binding = rules::PurchaseStoreOffer {
            purchase_request_id: rules::PurchaseRequestId::from_bytes(uuid(1)).map_err(|_| "id")?,
            account_id: crate::domain::AccountId::from_bytes(uuid(2)).map_err(|_| "id")?,
            character_id: crate::domain::CharacterId::from_bytes(uuid(3)).map_err(|_| "id")?,
            offer_key: "store:prey-wildcards-5".into(),
            catalog_revision: revision.into(),
            price: 1,
            currency: rules::CurrencyKind::TibiaCoin,
        };
        assert_eq!(
            services::platform_unit(wildcards, &binding).map(|unit| unit.0),
            Some(UNIT_KIND)
        );
        Ok(())
    }

    /// A paid order under any earlier catalogue can still be delivered: its offer keeps
    /// its quote, or it is a service that the journal alone resumes.
    #[test]
    fn every_offer_of_an_earlier_catalogue_can_finish_its_orders() -> Result<(), &'static str> {
        let active = load_active_catalogue(super::super::ITEM_CATALOGUE_JSON).ok_or("active")?;
        for (revision, document) in PLATFORM_PREDECESSORS.iter() {
            let old = RuntimeCatalogue::from_platform(document, revision).ok_or("predecessor")?;
            for offer in document["offers"].as_array().ok_or("offers")? {
                let key = offer["offer_key"].as_str().ok_or("offer key")?;
                assert!(
                    offer["purchasable"] != true
                        || old.rules.offer(key).is_some()
                        || active.service(key).is_some(),
                    "{revision} {key}"
                );
            }
        }
        Ok(())
    }

    fn uuid(last: u8) -> [u8; 16] {
        let mut id = [0; 16];
        (id[6], id[8], id[15]) = (0x70, 0x80, last);
        id
    }
}
