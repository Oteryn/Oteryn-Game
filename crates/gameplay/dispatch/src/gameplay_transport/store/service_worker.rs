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
        CHARACTER_SEX_CHANGE_OFFER, OpenStoreServicePurchase, OpenStoreServiceState,
        PurchaseRequest, StorePurchaseHistoryEntry, StoreServiceDecision, StoreServiceEffect,
        StoreServiceOffer, StoreServiceOperation, StoreServicePresence, StoreServicePublication,
        StoreServiceWait, UnansweredStoreService,
    },
};
use crate::native_admission_source::store::{
    DeliveryIntent, OperationCursor, OperationKind, ProtocolError, PurchaseResult,
    PurchaseStoreOffer, StoreClient, StoreOperation,
    service::{PRODUCT, ServiceCode, ServiceDelivery, ServiceIntent, ServiceRequest},
};
use std::{collections::BTreeSet, sync::Mutex};

type Authority<'a, 'b, 'c> = &'a ReconciledCharacterAuthority<'b, 'c>;

/// The operation stays pending and is tried again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unsettled {
    /// It settles without an operator.
    Later,
    /// It contradicts what this store or this build knows.
    Alarm(&'static str),
}

impl From<DurabilityError> for Unsettled {
    fn from(error: DurabilityError) -> Self {
        match error {
            DurabilityError::InvalidStoredState => Self::Alarm("STORED_STATE_INVALID"),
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

/// Log one alarm once per operation and reason.
#[derive(Default)]
struct Alarms(BTreeSet<(String, &'static str)>);

impl Alarms {
    const REMEMBERED: usize = 1024;

    fn raise(&mut self, subject: &str, reason: &'static str) {
        if self.0.len() >= Self::REMEMBERED {
            self.0.clear();
        }
        if self.0.insert((subject.to_owned(), reason)) {
            alarm(subject, reason);
        }
    }

    fn note<T>(&mut self, subject: &str, outcome: Result<T, Unsettled>) -> Option<T> {
        match outcome {
            Ok(value) => Some(value),
            Err(Unsettled::Alarm(reason)) => {
                self.raise(subject, reason);
                None
            }
            Err(Unsettled::Later) => None,
        }
    }
}

pub(super) fn alarm(subject: &str, reason: &'static str) {
    use oteryn_error_codes::{FieldValue, Level, Line};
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

fn bought(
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
    let decision = decide(root, authority, &source, intent, presence).await?;
    publish(
        root,
        authority,
        client,
        intent.operation_id(),
        &decision.receipt,
    )
    .await
}

/// Decide a DELIVER. Its receipt waits in the outbox.
pub(super) async fn decide(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    source: &str,
    intent: &ServiceIntent,
    presence: StoreServicePresence,
) -> Result<StoreServiceDecision, Unsettled> {
    let ServiceRequest::Deliver(delivery) = intent.request() else {
        return Err(Unsettled::Alarm("INTENT_KIND_UNEXPECTED"));
    };
    let offer = resolve(intent, delivery)?;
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
        Err(_) => return Err(Unsettled::Later),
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
        Err(_) => return Err(Unsettled::Later),
    }
    root.acknowledge_store_service_receipt(authority, operation, receipt.to_vec())
        .await?;
    Ok(())
}

/// Publish one receipt of the outbox. A decision that survived a restore is
/// published only after its intent was read again: Platform may have refunded the
/// unit since, and then nothing is published for it.
async fn publish_entry(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    entry: &StoreServicePublication,
) -> Result<(), Unsettled> {
    let operation = entry.operation_id.as_str();
    if let Some(earlier) = &entry.earlier {
        let kind = match entry.kind {
            StoreServiceOperation::Deliver => OperationKind::Deliver,
            StoreServiceOperation::Refund => OperationKind::RevokeUnclaimed,
        };
        match client.read_service(kind, operation).await {
            Ok(Some(_)) => {}
            Ok(None) => return Err(Unsettled::Alarm("INTENT_KIND_UNEXPECTED")),
            Err(ProtocolError::Refunded) => {
                return close(root, authority, entry.kind, operation).await;
            }
            Err(_) => return Err(Unsettled::Later),
        }
        // Platform may hold the receipt from before the restore: only its answer
        // was lost then, and the receipt of the new generation would conflict.
        let outcome = publish(root, authority, client, operation, earlier).await;
        if outcome != Err(Unsettled::Alarm("RECEIPT_CONFLICT")) {
            return outcome;
        }
    }
    publish(root, authority, client, operation, &entry.receipt).await
}

/// Publish one page of the outbox after the operation `after`. Returns the last
/// operation of the page and the operations that Platform did not take.
async fn publish_page(
    root: &DurabilityRoot,
    authority: Authority<'_, '_, '_>,
    client: &mut StoreClient,
    after: Option<&str>,
) -> Result<(Option<String>, Vec<(String, Unsettled)>), DurabilityError> {
    let source = client.source_authority().to_owned();
    let page = root
        .pending_store_service_receipts(authority, &source, after)
        .await?;
    let last = page.last().map(|entry| entry.operation_id.clone());
    let mut unsettled = Vec::new();
    for entry in page {
        if let Err(reason) = publish_entry(root, authority, client, &entry).await {
            unsettled.push((entry.operation_id, reason));
        }
    }
    Ok((last, unsettled))
}

/// The state that the Store outbox worker keeps between its ticks.
#[derive(Default)]
pub(in crate::gameplay_transport) struct Worker {
    alarms: Alarms,
    receipts: Option<String>,
    purchases: [u8; 16],
    ticks: u32,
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
        if self.ticks == 0 {
            self.settle_purchases(root, authority, client).await;
        }
        self.ticks = (self.ticks + 1) % Self::PURCHASE_TICKS;
    }

    async fn publish_pending(
        &mut self,
        root: &DurabilityRoot,
        authority: Authority<'_, '_, '_>,
        client: &mut StoreClient,
    ) {
        let after = self.receipts.take();
        let Ok((last, unsettled)) = publish_page(root, authority, client, after.as_deref()).await
        else {
            return;
        };
        self.receipts = last;
        for (operation, reason) in unsettled {
            self.alarms.note(&operation, Err::<(), _>(reason));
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
        // A refunded unit has no intent and so no unit kind. Its purchase is closed
        // by `settle_purchases`.
        match client
            .read_operation(OperationKind::Deliver, id)
            .await
            .ok()?
        {
            StoreOperation::Other(intent) => Some(intent),
            StoreOperation::Service(intent) => {
                let presence = StoreServicePresence::Worker;
                let outcome = deliver(root, authority, client, &intent, presence).await;
                self.alarms.note(id, outcome);
                None
            }
        }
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
            Err(ProtocolError::Refunded) => {
                close(root, authority, StoreServiceOperation::Refund, id).await
            }
            Ok(StoreOperation::Other(_)) | Err(_) => return,
        };
        self.alarms.note(id, outcome);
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
        let Ok(page) = root.open_store_service_purchases(authority, after).await else {
            return;
        };
        self.purchases = page.last().map_or([0; 16], |open| open.purchase_id);
        for open in page {
            match &open.state {
                OpenStoreServiceState::Accepted {
                    operation_id,
                    offer_key,
                    catalog_revision,
                } => {
                    // A delivery that Platform still offers is decided from the list.
                    if platform_offer(catalog_revision, offer_key).is_some_and(sold_as_service)
                        && client
                            .read_operation(OperationKind::Deliver, operation_id)
                            .await
                            == Err(ProtocolError::Refunded)
                    {
                        let kind = StoreServiceOperation::Deliver;
                        let outcome = close(root, authority, kind, operation_id).await;
                        self.alarms.note(operation_id, outcome);
                    }
                }
                OpenStoreServiceState::Unanswered(unanswered) => {
                    if in_conflict(&open.purchase_id) {
                        continue;
                    }
                    let outcome = answer(root, authority, client, &open, unanswered).await;
                    self.alarms.note(&uuid_text(&open.purchase_id), outcome);
                }
            }
        }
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
    let Some((quote, request)) = sent(open, unanswered) else {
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

/// The journal keeps only the digest of a request, so find the service offer that
/// has it. `None` is a purchase from before the unit kind `SERVICE`.
fn sent(
    open: &OpenStoreServicePurchase,
    unanswered: &UnansweredStoreService,
) -> Option<(rules::PurchaseStoreOffer, PurchaseRequest)> {
    super::platform_documents().find_map(|(revision, document)| {
        document["offers"]
            .as_array()?
            .iter()
            .filter(|offer| sold_as_service(offer))
            .find_map(|offer| {
                let quote = bought(
                    open.purchase_id,
                    open.account_id,
                    open.character_id,
                    revision,
                    offer["offer_key"].as_str()?,
                    listed(offer)?.0,
                )?;
                let request = open.request(unanswered, quote.binding_digest().into())?;
                Some((quote, request))
            })
    })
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
                Unsettled::Later => "TEMPORARILY_UNAVAILABLE",
            },
        }
    }
}

/// The services that Platform reopened for the restored store, in their order.
pub async fn reopened_store_services(
    client: &mut StoreClient,
) -> Result<Vec<ServiceIntent>, StoreServiceRestoreError> {
    let mut cursor = OperationCursor::default();
    let mut reopened = Vec::new();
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
            if entry.state != "REOPENED"
                || !matches!(
                    entry.operation_kind,
                    OperationKind::Deliver | OperationKind::RevokeUnclaimed
                )
            {
                continue;
            }
            match client
                .read_operation(entry.operation_kind, &entry.operation_id)
                .await
                .map_err(StoreServiceRestoreError::Platform)?
            {
                StoreOperation::Service(intent) => reopened.push(intent),
                StoreOperation::Other(_) => {}
            }
        }
    }
}

/// Give every reopened service its receipt while the nodes are stopped. An
/// unknown catalogue revision stops it before the first decision.
pub async fn restore_store_services(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    client: &mut StoreClient,
) -> Result<usize, StoreServiceRestoreError> {
    let reopened = reopened_store_services(client).await?;
    for intent in &reopened {
        if let ServiceRequest::Deliver(delivery) = intent.request() {
            resolve(intent, delivery).map_err(|reason| {
                StoreServiceRestoreError::unsettled(intent.operation_id(), reason)
            })?;
        }
    }
    for intent in &reopened {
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
    // A decision that survived the restore may still owe its receipt.
    let mut after = None;
    loop {
        let (last, unsettled) = publish_page(root, authority, client, after.as_deref())
            .await
            .map_err(StoreServiceRestoreError::Durability)?;
        if let Some((operation, reason)) = unsettled.into_iter().next() {
            return Err(StoreServiceRestoreError::unsettled(&operation, reason));
        }
        match last {
            Some(last) => after = Some(last),
            None => return Ok(reopened.len()),
        }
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
}
