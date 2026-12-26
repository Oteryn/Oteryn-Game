//! Settle Store services without a buyer session: decide listed operations,
//! publish their receipts and close purchases that lost their answer.
use super::catalogue::{
    CHARM_EXPANSION_UNLOCK, PERMANENT_PREY_SLOT_UNLOCK, StoreService, blessing_storage_key,
};
use super::{
    CATALOGUE, HIRELING_CATALOGUE, RetainedAnswer, currency_text, platform_currency,
    platform_document, platform_offer, rules, uuid_bytes, uuid_text, wire,
};
use crate::durability::{
    DurabilityError, DurabilityRoot,
    character_authority::ReconciledCharacterAuthority,
    store::{
        CHARACTER_SEX_CHANGE_OFFER, ExperienceRedemption, OpenStoreServicePurchase,
        OpenStoreServiceState, PurchaseRequest, StorePurchaseHistoryEntry, StoreServiceDecision,
        StoreServiceEffect, StoreServiceOffer, StoreServiceOperation, StoreServicePresence,
        StoreServicePublication, StoreServiceWait, UnansweredStoreService,
    },
};
use crate::native_admission_source::store::{
    DeliveryIntent, OperationCursor, OperationKind, ProtocolError, PurchaseResult,
    PurchaseStoreOffer, StoreClient, StoreOperation,
    service::{PRODUCT, ServiceCode, ServiceDelivery, ServiceIntent, ServiceRequest},
};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};

type Authority<'a, 'b, 'c> = &'a ReconciledCharacterAuthority<'b, 'c>;

/// The operation stays pending and is tried again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unsettled {
    /// It settles without an operator.
    Later,
    /// Platform takes no request before this delay.
    RateLimited(Duration),
    /// It contradicts what this store or this build knows.
    Alarm(&'static str),
}

impl From<DurabilityError> for Unsettled {
    fn from(error: DurabilityError) -> Self {
        match error {
            DurabilityError::InvalidStoredState => STORED_STATE_INVALID,
            _ => Self::Later,
        }
    }
}

impl From<StoreServiceWait> for Unsettled {
    fn from(wait: StoreServiceWait) -> Self {
        match wait {
            StoreServiceWait::InSession => Self::Later,
            StoreServiceWait::DifferentIntent => Self::Alarm("INTENT_CHANGED"),
            StoreServiceWait::OperationInUse => Self::Alarm("OPERATION_IN_USE"),
            StoreServiceWait::AlreadyApplied => Self::Alarm("REFUNDED_AFTER_DELIVERY"),
        }
    }
}

const UNKNOWN_REVISION: Unsettled = Unsettled::Alarm("CATALOGUE_REVISION_UNKNOWN");
const STORED_STATE_INVALID: Unsettled = Unsettled::Alarm("STORED_STATE_INVALID");

/// A read that failed. Platform keeps the intent of a listed operation, so a
/// failure that is not one of the connection needs an operator.
pub(super) fn unread(error: ProtocolError) -> Unsettled {
    match error {
        ProtocolError::RateLimited(delay) => Unsettled::RateLimited(delay),
        ProtocolError::Transport => Unsettled::Later,
        _ => Unsettled::Alarm("INTENT_UNREADABLE"),
    }
}

/// The alarms that this process logged.
static ALARMS: Mutex<BTreeSet<(String, &'static str)>> = Mutex::new(BTreeSet::new());
const REMEMBERED_ALARMS: usize = 1024;

/// Log one alarm once per operation and reason.
pub(super) fn alarm(subject: &str, reason: &'static str) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    {
        let mut alarms = ALARMS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if alarms.len() >= REMEMBERED_ALARMS {
            alarms.clear();
        }
        if !alarms.insert((subject.to_owned(), reason)) {
            return;
        }
    }
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &Line::new(
            Level::Error,
            "gameplay_transport",
            "store_service_unsettled",
        )
        .field("subject", FieldValue::Token(subject))
        .field("reason", FieldValue::Token(reason)),
    );
}

pub(super) const DEATH_REDEMPTION: &str = "store:death-redemption";
pub(super) const WEEKLY_TASK_EXPANSION: &str = "store:permanent-weekly-task-expansion";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct UnsoldServices {
    services: std::collections::BTreeMap<String, StoreService>,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static UNSOLD_SERVICES: std::sync::LazyLock<UnsoldServices> = std::sync::LazyLock::new(|| {
    let catalogue: UnsoldServices = serde_json::from_str(include_str!(
        "../../../../../../content/services/unsold-store-services.json"
    ))
    .expect("invalid embedded unsold-store-services");
    assert!(catalogue.services.values().all(|service| matches!(
        service,
        StoreService::TempleTeleport
            | StoreService::InstantRewardAccess { .. }
            | StoreService::MainCharacterChange
            | StoreService::Blessings { .. }
    ) && service.matches_price(1)));
    catalogue
});

#[test]
fn loads_unsold_store_services() {
    assert!(!UNSOLD_SERVICES.services.is_empty());
}

/// Services whose keys Platform does not sell yet. Offer and grant have the same key.
fn unsold(grant_key: &str) -> Option<StoreServiceEffect> {
    Some(StoreServiceEffect::Service(match grant_key {
        DEATH_REDEMPTION => return Some(StoreServiceEffect::DeathRedemption(None)),
        WEEKLY_TASK_EXPANSION => StoreService::WeeklyTaskExpansion,
        _ => *UNSOLD_SERVICES.services.get(grant_key)?,
    }))
}

fn effect(offer_key: &str, grant_key: &str) -> Option<StoreServiceEffect> {
    if let Some(blessing) = blessing_storage_key(grant_key) {
        return Some(StoreServiceEffect::Blessing(blessing.to_owned()));
    }
    match grant_key {
        CHARM_EXPANSION_UNLOCK => return Some(StoreServiceEffect::CharmExpansion),
        PERMANENT_PREY_SLOT_UNLOCK => return Some(StoreServiceEffect::PermanentPreySlot),
        wire::CHARACTER_NAME_CHANGE_OFFER => return Some(StoreServiceEffect::CharacterRename),
        CHARACTER_SEX_CHANGE_OFFER => return Some(StoreServiceEffect::CharacterSexChange),
        _ => {}
    }
    if let Some(effect) = unsold(grant_key).filter(|_| offer_key == grant_key) {
        return Some(effect);
    }
    if let Some(hireling) = HIRELING_CATALOGUE.as_ref()?.hireling(offer_key) {
        return match hireling.effect.as_str() {
            "unlock" => Some(StoreServiceEffect::HirelingUnlock(hireling.source_id)),
            "rename" => Some(StoreServiceEffect::HirelingRename),
            "sex_change" => Some(StoreServiceEffect::HirelingSexChange),
            _ => None,
        };
    }
    match CATALOGUE.as_ref()?.service(offer_key)? {
        StoreService::PreyWildcards { count } => Some(StoreServiceEffect::PreyWildcards(count)),
        StoreService::XpBoost { tier } => Some(StoreServiceEffect::XpBoost(tier)),
        _ => None,
    }
}

/// The price of a service offer and its one unit. Orders from before the unit
/// kind `SERVICE` name the same product as `COSMETIC`.
fn listed(offer: &serde_json::Value) -> Option<(u64, &serde_json::Value)> {
    let [unit] = offer["units"].as_array()?.as_slice() else {
        return None;
    };
    (unit["product_id"] == PRODUCT
        && matches!(unit["unit_kind"].as_str(), Some("SERVICE" | "COSMETIC"))
        && offer["currency"] == "COINS")
        .then_some(())?;
    Some((offer["unit_price"].as_str()?.parse().ok()?, unit))
}

fn sold_as_service(offer: &serde_json::Value) -> bool {
    listed(offer).is_some_and(|(_, unit)| unit["unit_kind"] == "SERVICE")
}

/// Whether an offer sells Prey wildcards or the permanent Prey slot as a service.
/// The Prey v2 offers sell the same.
pub(super) fn sells_prey(offer: &serde_json::Value) -> bool {
    sold_as_service(offer)
        && offer["offer_key"]
            .as_str()
            .zip(listed(offer).and_then(|(_, unit)| unit["grant_key"].as_str()))
            .and_then(|(offer, grant)| effect(offer, grant))
            .is_some_and(|effect| {
                matches!(
                    effect,
                    StoreServiceEffect::PreyWildcards(_) | StoreServiceEffect::PermanentPreySlot
                )
            })
}

pub(super) fn prey_service(revision: &str, offer_key: &str) -> bool {
    platform_offer(revision, offer_key).is_some_and(sells_prey)
}

pub(super) fn bought(
    purchase: [u8; 16],
    account: [u8; 16],
    character: [u8; 16],
    revision: &str,
    offer_key: &str,
    price: u64,
) -> Option<rules::PurchaseStoreOffer> {
    Some(rules::PurchaseStoreOffer {
        purchase_request_id: rules::PurchaseRequestId::from_bytes(purchase).ok()?,
        account_id: crate::domain::AccountId::from_bytes(account).ok()?,
        character_id: crate::domain::CharacterId::from_bytes(character).ok()?,
        offer_key: offer_key.to_owned(),
        catalog_revision: revision.to_owned(),
        price,
        currency: rules::CurrencyKind::TibiaCoin,
    })
}

/// The offer that an intent names. `Ok(None)` is an offer or a grant that its
/// known catalogue revision does not sell; an unknown revision decides nothing.
pub(super) fn resolve(
    intent: &ServiceIntent,
    delivery: &ServiceDelivery,
) -> Result<Option<StoreServiceOffer>, Unsettled> {
    if platform_document(&delivery.catalog_revision).is_none() {
        return Err(UNKNOWN_REVISION);
    }
    let Some((price, unit)) =
        platform_offer(&delivery.catalog_revision, &delivery.offer_key).and_then(listed)
    else {
        return Ok(None);
    };
    if unit["grant_key"] != delivery.grant_key.as_str() {
        return Ok(None);
    }
    let Some(effect) = effect(&delivery.offer_key, &delivery.grant_key) else {
        return Ok(None);
    };
    let quote = uuid_bytes(&delivery.purchase_request_id)
        .zip(uuid_bytes(intent.account_id()))
        .zip(uuid_bytes(&delivery.character_id))
        .and_then(|((purchase, account), character)| {
            bought(
                purchase,
                account,
                character,
                &delivery.catalog_revision,
                &delivery.offer_key,
                price,
            )
        })
        .ok_or(Unsettled::Alarm("INTENT_IDENTITY_INVALID"))?;
    Ok(Some(StoreServiceOffer {
        effect,
        quote_binding: quote.binding_digest().into(),
        price,
    }))
}

/// Decide a DELIVER and publish its receipt. A receipt that could not be sent
/// stays in the outbox.
async fn deliver(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    intent: &ServiceIntent,
    presence: StoreServicePresence,
) -> Result<(), Unsettled> {
    let source = client.source_authority().to_owned();
    let decision = decide(root, authority, &source, intent, presence, None).await?;
    publish(
        root,
        authority,
        client,
        intent.operation_id(),
        &decision.receipt,
    )
    .await
}

/// Decide a DELIVER. Its receipt waits in the outbox. `redemption` is the progression
/// policy of the deciding session.
pub(super) async fn decide(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    source: &str,
    intent: &ServiceIntent,
    presence: StoreServicePresence,
    redemption: Option<Arc<dyn ExperienceRedemption>>,
) -> Result<StoreServiceDecision, Unsettled> {
    let ServiceRequest::Deliver(delivery) = intent.request() else {
        return Err(Unsettled::Alarm("INTENT_KIND_UNEXPECTED"));
    };
    let mut offer = resolve(intent, delivery)?;
    if let Some(StoreServiceOffer {
        effect: StoreServiceEffect::DeathRedemption(policy),
        ..
    }) = &mut offer
    {
        *policy = redemption;
    }
    let decision = root
        .decide_store_service(authority, source, intent, offer, presence)
        .await??;
    if decision.fresh && decision.code == ServiceCode::IntentInvalid {
        alarm(intent.operation_id(), "INTENT_CONTRADICTS_PURCHASE");
    }
    Ok(decision)
}

/// Decide a refund together with its delivery and publish the refund receipt. The
/// receipt of the delivery follows from the outbox.
async fn refund(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    intent: &ServiceIntent,
) -> Result<(), Unsettled> {
    let ServiceRequest::Refund {
        delivery_operation_id,
    } = intent.request()
    else {
        return Err(Unsettled::Alarm("INTENT_KIND_UNEXPECTED"));
    };
    let delivery = match client
        .read_service(OperationKind::Deliver, delivery_operation_id)
        .await
    {
        Ok(Some(delivery)) => Some(delivery),
        Err(ProtocolError::Refunded) => None,
        Ok(None) => return Err(Unsettled::Alarm("REFUND_OF_ANOTHER_KIND")),
        Err(error) => return Err(unread(error)),
    };
    let source = client.source_authority().to_owned();
    let decision = root
        .decide_store_service_refund(authority, &source, intent, delivery.as_ref())
        .await??;
    publish(
        root,
        authority,
        client,
        intent.operation_id(),
        &decision.receipt,
    )
    .await
}

pub(super) async fn close(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    kind: StoreServiceOperation,
    operation: &str,
) -> Result<(), Unsettled> {
    root.close_refunded_store_service(authority, kind, operation)
        .await??;
    Ok(())
}

pub(super) async fn publish(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    operation: &str,
    receipt: &[u8],
) -> Result<(), Unsettled> {
    match client.publish_receipt(receipt).await {
        Ok(()) => {}
        // Platform holds another decision: this store runs on an abandoned timeline.
        Err(ProtocolError::Conflict) => return Err(Unsettled::Alarm("RECEIPT_CONFLICT")),
        Err(ProtocolError::RateLimited(delay)) => return Err(Unsettled::RateLimited(delay)),
        Err(ProtocolError::Transport) => return Err(Unsettled::Later),
        Err(_) => return Err(Unsettled::Alarm("RECEIPT_REFUSED")),
    }
    root.acknowledge_store_service_receipt(authority, operation, receipt.to_vec())
        .await?;
    Ok(())
}

/// Publish one decision of the outbox. Platform may hold its receipt from any
/// generation before a restore: only the answer was lost then, and every other
/// receipt conflicts. When all conflict, Platform may have refunded the unit, and
/// then nothing is left to publish.
async fn publish_entry(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    entry: &StoreServicePublication,
) -> Result<(), Unsettled> {
    let operation = entry.operation_id.as_str();
    for receipt in entry.earlier.iter().chain([&entry.receipt]) {
        let outcome = publish(root, authority, client, operation, receipt).await;
        if outcome != Err(Unsettled::Alarm("RECEIPT_CONFLICT")) {
            return outcome;
        }
    }
    let kind = match entry.kind {
        StoreServiceOperation::Deliver => OperationKind::Deliver,
        StoreServiceOperation::Refund => OperationKind::RevokeUnclaimed,
    };
    match client.read_service(kind, operation).await {
        Err(ProtocolError::Refunded) => close(root, authority, entry.kind, operation).await,
        Err(error @ (ProtocolError::RateLimited(_) | ProtocolError::Transport)) => {
            Err(unread(error))
        }
        _ => Err(Unsettled::Alarm("RECEIPT_CONFLICT")),
    }
}

/// One published page of the outbox.
struct Published {
    /// The last operation that Platform was asked about.
    last: Option<String>,
    /// The operations that Platform did not take.
    unsettled: Vec<(String, Unsettled)>,
}

/// Publish one page of the outbox after the operation `after`. A rate limit ends
/// the page before the operation that met it.
async fn publish_page(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    after: Option<String>,
) -> Result<Published, DurabilityError> {
    let source = client.source_authority().to_owned();
    let page = root
        .pending_store_service_receipts(authority, &source, after.as_deref())
        .await?;
    let mut unsettled = Vec::new();
    if page.is_empty() {
        return Ok(Published {
            last: None,
            unsettled,
        });
    }
    let mut last = after;
    for entry in page {
        let (operation, outcome) = match entry {
            Ok(entry) => {
                let outcome = publish_entry(root, authority, client, &entry).await;
                (entry.operation_id, outcome)
            }
            Err(operation) => (operation, Err(STORED_STATE_INVALID)),
        };
        if let Err(reason) = outcome {
            unsettled.push((operation.clone(), reason));
            if matches!(reason, Unsettled::RateLimited(_)) {
                break;
            }
        }
        last = Some(operation);
    }
    Ok(Published { last, unsettled })
}

/// The state that the Store outbox worker keeps between its ticks.
#[derive(Default)]
pub(in crate::gameplay_transport) struct Worker {
    receipts: Option<String>,
    purchases: [u8; 16],
    ticks: u32,
    pause: Option<Duration>,
}

impl Worker {
    /// Open purchases change slowly: look at them once a minute.
    const PURCHASE_TICKS: u32 = 12;

    pub(super) async fn tick(
        &mut self,
        root: &DurabilityRoot,
        authority: Authority<'_, '_, '_>,
        client: &mut StoreClient,
    ) {
        self.publish_pending(root, authority, client).await;
        if self.ticks == 0 && self.pause.is_none() {
            self.settle_purchases(root, authority, client).await;
        }
        if self.pause.is_none() {
            self.ticks = (self.ticks + 1) % Self::PURCHASE_TICKS;
        }
    }

    /// How long Platform told the worker to wait. It asks for nothing before that.
    pub(super) fn paused(&mut self) -> Option<Duration> {
        self.pause.take()
    }

    fn note(&mut self, subject: &str, outcome: Result<(), Unsettled>) {
        match outcome {
            Ok(()) | Err(Unsettled::Later) => {}
            Err(Unsettled::RateLimited(delay)) => self.pause = Some(delay),
            Err(Unsettled::Alarm(reason)) => alarm(subject, reason),
        }
    }

    pub(in crate::gameplay_transport) async fn publish_pending(
        &mut self,
        root: &DurabilityRoot,
        authority: Authority<'_, '_, '_>,
        client: &mut StoreClient,
    ) {
        let after = self.receipts.take();
        match publish_page(root, authority, client, after).await {
            Ok(Published { last, unsettled }) => {
                self.receipts = last;
                for (operation, reason) in unsettled {
                    self.note(&operation, Err(reason));
                }
            }
            Err(error) => self.note("receipts", Err(error.into())),
        }
    }

    /// Settle a listed DELIVER when it is a service. Returns the intent of another
    /// unit kind.
    pub(super) async fn deliver_listed(
        &mut self,
        root: &DurabilityRoot,
        authority: Authority<'_, '_, '_>,
        client: &mut StoreClient,
        id: &str,
    ) -> Option<DeliveryIntent> {
        let outcome = match client.read_operation(OperationKind::Deliver, id).await {
            Ok(StoreOperation::Other(intent)) => return Some(*intent),
            Ok(StoreOperation::Service(intent)) => {
                let presence = StoreServicePresence::Worker;
                deliver(root, authority, client, &intent, presence).await
            }
            // A refunded unit has no intent and so no unit kind. Its purchase is
            // closed by `settle_purchases`.
            Err(ProtocolError::Refunded) => Ok(()),
            Err(error) => Err(unread(error)),
        };
        self.note(id, outcome);
        None
    }

    pub(super) async fn refund_listed(
        &mut self,
        root: &DurabilityRoot,
        authority: Authority<'_, '_, '_>,
        client: &mut StoreClient,
        id: &str,
    ) {
        let outcome = match client
            .read_operation(OperationKind::RevokeUnclaimed, id)
            .await
        {
            Ok(StoreOperation::Service(intent)) => refund(root, authority, client, &intent).await,
            Ok(StoreOperation::Other(intent)) => {
                super::item_refund::revoke(root, client, &intent).await
            }
            Err(ProtocolError::Refunded) => {
                close(root, authority, StoreServiceOperation::Refund, id).await
            }
            Err(error) => Err(unread(error)),
        };
        self.note(id, outcome);
    }

    /// Settle one page of service purchases that hold a reservation without a
    /// decision.
    pub(in crate::gameplay_transport) async fn settle_purchases(
        &mut self,
        root: &DurabilityRoot,
        authority: Authority<'_, '_, '_>,
        client: &mut StoreClient,
    ) {
        let after = std::mem::take(&mut self.purchases);
        let page = match root.open_store_service_purchases(authority, after).await {
            Ok(page) => page,
            Err(error) => return self.note("purchases", Err(error.into())),
        };
        if !page.is_empty() {
            self.purchases = after;
        }
        for open in page {
            let purchase = uuid_text(&open.purchase_id);
            let (subject, outcome) = match &open.state {
                OpenStoreServiceState::Accepted {
                    operation_id,
                    offer_key,
                    catalog_revision,
                } => (
                    operation_id,
                    accepted(
                        root,
                        authority,
                        client,
                        operation_id,
                        offer_key,
                        catalog_revision,
                    )
                    .await,
                ),
                OpenStoreServiceState::Unanswered(_) if in_conflict(&open.purchase_id) => {
                    (&purchase, Ok(()))
                }
                OpenStoreServiceState::Unanswered(unanswered) => (
                    &purchase,
                    answer(root, authority, client, &open, unanswered).await,
                ),
                OpenStoreServiceState::Unreadable => (&purchase, Err(STORED_STATE_INVALID)),
            };
            self.note(subject, outcome);
            if self.pause.is_some() {
                return;
            }
            self.purchases = open.purchase_id;
        }
    }
}

/// Close an accepted purchase that Platform refunded. A delivery that Platform still
/// offers is decided from the list.
async fn accepted(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    operation_id: &str,
    offer_key: &str,
    catalog_revision: &str,
) -> Result<(), Unsettled> {
    if platform_document(catalog_revision).is_none() {
        return Err(UNKNOWN_REVISION);
    }
    if !platform_offer(catalog_revision, offer_key).is_some_and(sold_as_service) {
        return Ok(());
    }
    match client
        .read_operation(OperationKind::Deliver, operation_id)
        .await
    {
        Ok(_) => Ok(()),
        Err(ProtocolError::Refunded) => {
            let kind = StoreServiceOperation::Deliver;
            close(root, authority, kind, operation_id).await
        }
        Err(error) => Err(unread(error)),
    }
}

/// Purchases whose request Platform answered with a conflict. The stored answer may
/// be ACCEPTED, so the reservation stays, and this process does not ask again.
static CONFLICTED: Mutex<BTreeSet<[u8; 16]>> = Mutex::new(BTreeSet::new());

pub(super) fn in_conflict(purchase: &[u8; 16]) -> bool {
    CONFLICTED
        .lock()
        .is_ok_and(|conflicted| conflicted.contains(purchase))
}

pub(super) fn conflict(purchase: [u8; 16]) -> Unsettled {
    if let Ok(mut conflicted) = CONFLICTED.lock() {
        conflicted.insert(purchase);
    }
    Unsettled::Alarm("PURCHASE_CONFLICT")
}

/// What a restart does.
#[cfg(test)]
pub(in crate::gameplay_transport) fn forget_conflict(purchase: &[u8; 16]) {
    if let Ok(mut conflicted) = CONFLICTED.lock() {
        conflicted.remove(purchase);
    }
}

/// Repeat the exact purchase request that was sent and never answered. Platform
/// answers a request it knows from its journal.
async fn answer(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    open: &OpenStoreServicePurchase,
    unanswered: &UnansweredStoreService,
) -> Result<(), Unsettled> {
    let Some((quote, request)) = sent(open, unanswered)? else {
        return Ok(());
    };
    let currency = platform_currency(quote.currency).map_err(|_| Unsettled::Later)?;
    let result = client
        .purchase(
            &PurchaseStoreOffer {
                purchase_request_id: uuid_text(&open.purchase_id),
                account_id: uuid_text(&open.account_id),
                character_id: uuid_text(&open.character_id),
                world_id: uuid_text(&open.world_id),
                catalog_revision: quote.catalog_revision.clone(),
                offer_key: quote.offer_key.clone(),
                currency: currency.into(),
                unit_price: quote.price.to_string(),
                quantity: 1,
            },
            "SERVICE",
        )
        .await
        .map_err(|error| match error {
            ProtocolError::Conflict => conflict(open.purchase_id),
            ProtocolError::RateLimited(delay) => Unsettled::RateLimited(delay),
            _ => Unsettled::Later,
        })?;
    let history = match &result {
        PurchaseResult::Accepted { order_id, .. } => Some(StorePurchaseHistoryEntry {
            order_id: uuid_bytes(order_id).ok_or(Unsettled::Later)?,
            offer_key: quote.offer_key,
            catalog_revision: quote.catalog_revision,
            price: quote.price,
            currency: currency_text(quote.currency).into(),
        }),
        _ => None,
    };
    let bytes = serde_json::to_vec(&RetainedAnswer::of(&result)).map_err(|_| Unsettled::Later)?;
    root.record_store_service_answer(authority, request, bytes, history)
        .await
        .map_err(|_| Unsettled::Later)?;
    Ok(())
}

/// The journal keeps only the digest of a request, so find the offer that has it.
/// `Ok(None)` is a purchase from before the unit kind `SERVICE`. A request that no
/// known catalogue explains cannot be repeated.
fn sent(
    open: &OpenStoreServicePurchase,
    unanswered: &UnansweredStoreService,
) -> Result<Option<(rules::PurchaseStoreOffer, PurchaseRequest)>, Unsettled> {
    super::platform_documents()
        .find_map(|(revision, document)| {
            document["offers"].as_array()?.iter().find_map(|offer| {
                let quote = bought(
                    open.purchase_id,
                    open.account_id,
                    open.character_id,
                    revision,
                    offer["offer_key"].as_str()?,
                    listed(offer)?.0,
                )?;
                let request = open.request(unanswered, quote.binding_digest().into())?;
                Some(sold_as_service(offer).then_some((quote, request)))
            })
        })
        .ok_or(UNKNOWN_REVISION)
}

/// Why a restore could not settle its reopened services. Every service stays as it
/// was decided so far, and the command can run again.
#[derive(Debug)]
pub enum StoreServiceRestoreError {
    Platform(ProtocolError),
    Durability(DurabilityError),
    Unsettled {
        operation_id: String,
        reason: &'static str,
    },
}

impl std::fmt::Display for StoreServiceRestoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Platform(error) => write!(formatter, "the Platform Store refused: {error:?}"),
            Self::Durability(error) => write!(formatter, "{error}"),
            Self::Unsettled {
                operation_id,
                reason,
            } => write!(formatter, "Store service {operation_id}: {reason}"),
        }
    }
}

impl std::error::Error for StoreServiceRestoreError {}

impl StoreServiceRestoreError {
    fn unsettled(operation: &str, reason: Unsettled) -> Self {
        Self::Unsettled {
            operation_id: operation.to_owned(),
            reason: match reason {
                Unsettled::Alarm(reason) => reason,
                Unsettled::Later | Unsettled::RateLimited(_) => "TEMPORARILY_UNAVAILABLE",
            },
        }
    }
}

/// What Platform reopened for the restored store, in its order.
#[derive(Default)]
pub struct ReopenedStoreServices {
    pub open: Vec<ServiceIntent>,
    /// Operations whose unit Platform has refunded. There is nothing left to apply
    /// or to publish.
    pub refunded: Vec<(StoreServiceOperation, String)>,
}

pub async fn reopened_store_services(
    client: &mut StoreClient,
) -> Result<ReopenedStoreServices, StoreServiceRestoreError> {
    let mut cursor = OperationCursor::default();
    let mut reopened = ReopenedStoreServices::default();
    loop {
        let page = client
            .reconcile(&cursor)
            .await
            .map_err(StoreServiceRestoreError::Platform)?;
        let Some(last) = page.operations.last() else {
            return Ok(reopened);
        };
        cursor = OperationCursor {
            after_source_revision: last.source_revision.clone(),
            after_operation_id: last.operation_id.clone(),
        };
        for entry in page.operations {
            let kind = match entry.operation_kind {
                OperationKind::Deliver => StoreServiceOperation::Deliver,
                OperationKind::RevokeUnclaimed => StoreServiceOperation::Refund,
                _ => continue,
            };
            if entry.state != "REOPENED" {
                continue;
            }
            match client
                .read_operation(entry.operation_kind, &entry.operation_id)
                .await
            {
                Ok(StoreOperation::Service(intent)) => reopened.open.push(*intent),
                Ok(StoreOperation::Other(_)) => {}
                Err(ProtocolError::Refunded) => {
                    reopened.refunded.push((kind, entry.operation_id));
                }
                Err(error) => return Err(StoreServiceRestoreError::Platform(error)),
            }
        }
    }
}

/// Settle every reopened service while the nodes are stopped, and return how many.
/// An unknown catalogue revision stops it before the first decision.
pub async fn restore_store_services(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    client: &mut StoreClient,
) -> Result<usize, StoreServiceRestoreError> {
    let ReopenedStoreServices { open, refunded } = reopened_store_services(client).await?;
    for intent in &open {
        if let ServiceRequest::Deliver(delivery) = intent.request() {
            resolve(intent, delivery).map_err(|reason| {
                StoreServiceRestoreError::unsettled(intent.operation_id(), reason)
            })?;
        }
    }
    for intent in &open {
        match intent.request() {
            ServiceRequest::Deliver(_) => {
                deliver(
                    root,
                    authority,
                    client,
                    intent,
                    StoreServicePresence::Restore,
                )
                .await
            }
            ServiceRequest::Refund { .. } => refund(root, authority, client, intent).await,
        }
        .map_err(|reason| StoreServiceRestoreError::unsettled(intent.operation_id(), reason))?;
    }
    let mut settled = open.len();
    // One operation that cannot be closed does not hold up the others.
    let mut first = None;
    for (kind, operation) in refunded {
        match close(root, authority, kind, &operation).await {
            Ok(()) => settled += 1,
            // Another Store profile owns this operation.
            Err(Unsettled::Alarm("OPERATION_IN_USE")) => {}
            Err(reason) => first = first.or(Some((operation, reason))),
        }
    }
    // A decision that survived the restore may still owe its receipt.
    let mut after = None;
    loop {
        let page = publish_page(root, authority, client, after)
            .await
            .map_err(StoreServiceRestoreError::Durability)?;
        let limited = page
            .unsettled
            .iter()
            .any(|(_, reason)| matches!(reason, Unsettled::RateLimited(_)));
        first = first.or(page.unsettled.into_iter().next());
        if page.last.is_none() || limited {
            break;
        }
        after = page.last;
    }
    match first {
        Some((operation, reason)) => Err(StoreServiceRestoreError::unsettled(&operation, reason)),
        None => Ok(settled),
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn every_service_of_the_catalogue_has_its_own_effect() -> Result<(), &'static str> {
        let revision = super::super::active_catalogue_revision();
        let document = platform_document(revision).ok_or("active catalogue")?;
        let mut effects = BTreeSet::new();
        let mut services = 0;
        for offer in document["offers"].as_array().ok_or("offers")? {
            if !sold_as_service(offer) {
                continue;
            }
            services += 1;
            let key = offer["offer_key"].as_str().ok_or("offer key")?;
            let (_, unit) = platform_offer(revision, key)
                .and_then(listed)
                .ok_or("listed offer")?;
            let grant = unit["grant_key"].as_str().ok_or("grant key")?;
            let effect = effect(key, grant).ok_or(key).inspect_err(|key| {
                eprintln!("{key} has no effect");
            });
            effects.insert(format!("{:?}", effect.map_err(|_| "effect")?));
        }
        assert!(services > 0);
        assert_eq!(effects.len(), services);
        Ok(())
    }

    #[test]
    fn every_service_that_is_not_on_sale_yet_has_its_own_effect() {
        let mut effects = BTreeSet::new();
        for key in UNSOLD {
            effects.insert(format!("{:?}", effect(key, key)));
            assert!(effect("store:another-offer", key).is_none(), "{key}");
        }
        assert!(!effects.contains("None"));
        assert_eq!(effects.len(), UNSOLD.len());
    }

    const UNSOLD: [&str; 8] = [
        "store:blessings:all-regular-1",
        "store:blessings:all-regular-5",
        "store:blessings:twist-of-fate-5",
        "store:death-redemption",
        "store:temple-teleport",
        "store:permanent-weekly-task-expansion",
        "store:instant-reward-access-30",
        "store:main-character-change",
    ];

    const PURCHASE: &str = "019b0000-0000-7000-8000-000000000001";
    const CHARACTER: &str = "019b0000-0000-7000-8000-000000000002";

    fn deliver_intent(revision: &str, offer: &str, grant: &str) -> String {
        format!(
            "{{\"contract_version\":1,\"operation_kind\":\"DELIVER\",\
             \"issuer_authority\":\"OTERYN_PLATFORM_STORE_AUTHORITY\",\"source_revision\":\"1\",\
             \"operation_id\":\"019b0000-0000-7000-8000-000000000003\",\
             \"order_id\":\"019b0000-0000-7000-8000-000000000004\",\
             \"purchase_request_id\":\"{PURCHASE}\",\
             \"entitlement_id\":\"019b0000-0000-7000-8000-000000000005\",\
             \"account_id\":\"019b0000-0000-7000-8000-000000000006\",\
             \"character_id\":\"{CHARACTER}\",\
             \"world_id\":\"019b0000-0000-7000-8000-000000000007\",\
             \"product_id\":\"{PRODUCT}\",\"product_version\":\"1\",\"unit_kind\":\"SERVICE\",\
             \"catalog_revision\":\"{revision}\",\"offer_key\":\"{offer}\",\
             \"grant_key\":\"{grant}\",\"grant_revision\":\"1\",\"quantity\":1,\
             \"issued_at_source\":\"1\",\"audience\":\"OTERYN_GAME_STORE\"}}"
        )
    }

    const REFUND: &str = "{\"contract_version\":1,\"operation_kind\":\"REVOKE_UNCLAIMED\",\
        \"issuer_authority\":\"OTERYN_PLATFORM_STORE_AUTHORITY\",\"source_revision\":\"2\",\
        \"operation_id\":\"019b0000-0000-7000-8000-000000000008\",\
        \"delivery_operation_id\":\"019b0000-0000-7000-8000-000000000003\",\
        \"entitlement_id\":\"019b0000-0000-7000-8000-000000000005\",\
        \"account_id\":\"019b0000-0000-7000-8000-000000000006\",\
        \"product_id\":\"oteryn.store.character_service\",\"product_version\":\"1\",\
        \"unit_kind\":\"SERVICE\",\"reversal_reason\":\"REFUND\",\"issued_at_source\":\"2\",\
        \"audience\":\"OTERYN_GAME_STORE\"}";

    /// The settlement of these codes is proven with PostgreSQL. Here the wire takes
    /// the intent of every service offer, the worker finds its effect at the listed
    /// price, and a delivery, a refusal and a refund of it have a receipt.
    #[test]
    fn every_service_of_the_catalogue_can_be_delivered_refused_and_refunded() -> Result<(), String>
    {
        let active = super::super::active_catalogue_revision();
        // An order bought before a catalogue switch is delivered after it.
        let selling: Vec<_> = super::super::platform_documents()
            .filter(|(_, document)| {
                document["offers"]
                    .as_array()
                    .is_some_and(|offers| offers.iter().any(sold_as_service))
            })
            .collect();
        assert!(selling.iter().any(|(revision, _)| *revision == active));
        assert!(selling.iter().any(|(revision, _)| *revision != active));
        let encode = |intent: &ServiceIntent, code: ServiceCode| {
            crate::native_admission_source::store::service::receipt(
                "oteryn-game/store-consumer",
                intent,
                code,
                "1",
                "1",
            )
            .map_err(|error| format!("{code:?}: {error:?}"))
        };
        for (revision, offer) in selling.iter().flat_map(|(revision, document)| {
            let offers = document["offers"].as_array().into_iter().flatten();
            offers.map(move |offer| (*revision, offer))
        }) {
            let units = offer["units"].as_array().ok_or("units")?;
            if units.iter().all(|unit| unit["unit_kind"] != "SERVICE") {
                continue;
            }
            let key = offer["offer_key"].as_str().ok_or("offer key")?;
            assert!(super::super::service_session::sold(revision, key), "{key}");
            let grant = units[0]["grant_key"].as_str().ok_or("grant key")?;
            let price = offer["unit_price"].as_str().ok_or("price")?;
            let intent = ServiceIntent::decode(deliver_intent(revision, key, grant).as_bytes())
                .map_err(|error| format!("{key}: {error:?}"))?;
            let ServiceRequest::Deliver(delivery) = intent.request() else {
                return Err(format!("{key}: not a delivery"));
            };
            let found = resolve(&intent, delivery)
                .map_err(|error| format!("{key}: {error:?}"))?
                .ok_or_else(|| format!("{key} is not sold"))?;
            assert_eq!(found.price.to_string(), price, "{key}");
            let sold = effect(key, grant).ok_or_else(|| format!("{key} has no effect"))?;
            assert_eq!(format!("{:?}", found.effect), format!("{sold:?}"), "{key}");
            for code in [
                ServiceCode::Ok,
                ServiceCode::TargetIneligible,
                ServiceCode::LineRevoked,
            ] {
                encode(&intent, code).map_err(|error| format!("{key}: {error}"))?;
            }
        }
        // A refund names the delivery and not the offer.
        let refund = ServiceIntent::decode(REFUND.as_bytes()).map_err(|e| format!("{e:?}"))?;
        for code in [ServiceCode::Ok, ServiceCode::LineAlreadyClaimed] {
            encode(&refund, code)?;
        }
        Ok(())
    }
}
