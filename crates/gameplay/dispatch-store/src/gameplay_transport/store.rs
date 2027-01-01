//! STORE_V1 (capability 154): the admitted catalogue page with the Platform balance, and a
//! purchase the Platform debits and the appropriate Game owner fulfills. Platform owns the
//! balance, debit and order ledger. Game retains the request binding and its answer
//! (`store_purchase_requests`) and the delivery receipt of each operation.
#[path = "store/character_services.rs"]
mod character_services;
#[path = "store/cosmetic_tokens.rs"]
mod cosmetic_tokens;
pub use character_services::recover_at_login;
#[path = "store/claim.rs"]
pub mod claim;
#[path = "store/coin_history.rs"]
mod coin_history;
#[path = "store/delivery_status.rs"]
pub mod delivery_status;
#[path = "store/host.rs"]
mod host;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_inbox::{RewardClaimInboxMintOutput, RewardClaimInboxMintRequest};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::store::PreyStoreProduct;
use crate::durability::store::{
    DeliveryIdentity, DeliveryPlan, HirelingServiceDeliveryPlan, HirelingStoreAction,
    HirelingStorePurchase, PurchaseRequest, PurchaseRequestState, StoreBlessingDelivery,
    StorePurchaseHistoryEntry,
};
use crate::foundation::{CommandId, CommandRef};
use crate::native_admission_source::store::{
    ProtocolError, PurchaseResult, PurchaseStoreOffer, StoreClient,
};
pub use delivery_status::run_store_delivery_status_reconciliation;
pub use host::StoreHost;
use host::{
    AdmittedSession, FreshAdmissionStore, Hosted, generation_inbox_item_facts,
    generation_item_facts,
};
use oteryn_gameplay_economy::store as rules;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::refusal_detail::{
    RefusalDetail, append_command_refusal_detail, command_refusal_detail_selected,
};
use oteryn_protocol_oteryn::store as wire;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Arc, LazyLock};

#[path = "store/browse.rs"]
mod browse;
#[path = "store/catalogue.rs"]
mod catalogue;
#[path = "store/prey_outbox.rs"]
mod prey_outbox;
#[path = "store/prey_retry.rs"]
mod prey_retry;
#[path = "store/prey_v2.rs"]
mod prey_v2;
pub use prey_v2::price_list_pair as prey_store_price_list_pair;
#[path = "store/purchase_recovery.rs"]
pub mod purchase_recovery;
#[path = "store/receipt_outbox.rs"]
pub mod receipt_outbox;
#[path = "store/service_session.rs"]
mod service_session;
#[path = "store/service_worker.rs"]
pub mod service_worker;
pub use service_worker::{
    ReopenedStoreServices, StoreServiceRestoreError, reopened_store_services,
    restore_store_services,
};
#[path = "store/services.rs"]
mod services;
pub use receipt_outbox::{
    drain_prey_store_recovery, run_prey_store_recovery, run_retained_store_reconciliation,
    run_store_receipt_outbox,
};
#[path = "store/drinks.rs"]
mod drinks;
#[path = "store/hireling.rs"]
mod hireling;
#[path = "store/inbox.rs"]
mod inbox;
#[path = "store/item_refund.rs"]
mod item_refund;
pub use catalogue::RuntimeCatalogue;
use catalogue::currency_text;
pub use purchase_recovery::purchase_refusal;

/// The node's Platform Store client; `None` refuses every purchase as disabled.
pub type StorePlatform = Arc<tokio::sync::Mutex<StoreClient>>;

/// Capability 753 is meaningful only with the ordinary Store owner.
pub fn offer_paid_awaiting_delivery(
    base: &[host::OfferedCapability],
    available: bool,
) -> Vec<host::OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1)
        .collect()
}

/// Operator-owned restore switch. Read/reconciliation/delivery availability is independent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorePurchaseMode {
    #[default]
    Enabled,
    DisabledRestoredBackup,
}

impl StorePurchaseMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::DisabledRestoredBackup => "disabled_restored_backup",
        }
    }
}

/// Add STORE_V1 only when its client is composed. Cache the bounded static base sets,
/// as the other conditional capability offers do.
pub fn with_store_offer(
    base: &'static [host::OfferedCapability],
    configured: bool,
) -> &'static [host::OfferedCapability] {
    if !configured {
        return base;
    }
    type Set = &'static [host::OfferedCapability];
    static CACHE: std::sync::Mutex<Vec<(Set, Set)>> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, set)) = cache.iter().find(|(key, _)| *key == base) {
        return set;
    }
    let mut set = base.to_vec();
    if !set.iter().any(|row| row.id == wire::CAPABILITY_STORE_V1) {
        set.push(host::OfferedCapability {
            id: wire::CAPABILITY_STORE_V1,
            requires: &[],
        });
    }
    if !set
        .iter()
        .any(|row| row.id == wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1)
    {
        set.push(host::OfferedCapability {
            id: wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1,
            requires: &[wire::CAPABILITY_STORE_V1],
        });
    }
    if !set
        .iter()
        .any(|row| row.id == wire::cosmetic_tokens::CAPABILITY)
    {
        set.push(host::OfferedCapability {
            id: wire::cosmetic_tokens::CAPABILITY,
            requires: &[wire::CAPABILITY_STORE_V1],
        });
    }
    for id in [
        wire::browse::CAPABILITY_HOME_V1,
        wire::CAPABILITY_NAME_INPUT_V1,
        wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1,
        wire::CAPABILITY_STORE_REFUSAL_REASON_V1,
    ] {
        if !set.iter().any(|row| row.id == id) {
            set.push(host::OfferedCapability {
                id,
                requires: &[wire::CAPABILITY_STORE_V1],
            });
        }
    }
    set.sort_by_key(|row| row.id);
    let set: Set = Box::leak(set.into_boxed_slice());
    cache.push((base, set));
    set
}

async fn purchase_with_mode(
    mode: StorePurchaseMode,
    retained: impl std::future::Future<Output = Option<bool>>,
    purchase: impl std::future::Future<Output = Option<wire::StorePurchaseResult>>,
) -> Option<wire::StorePurchaseResult> {
    // Sent may already have debited Platform: reconcile the original request ID even
    // after restore. Already-debited delivery/polling is deliberately outside this gate.
    if mode == StorePurchaseMode::DisabledRestoredBackup && !retained.await? {
        return Some(refusal(wire::StorePurchaseCode::PurchaseDisabled));
    }
    purchase.await
}

const ITEM_CATALOGUE_JSON: &[u8] =
    include_bytes!("../../../../../rulesets/economy/store/catalogue.json");
const HIRELING_CATALOGUE_JSON: &[u8] =
    include_bytes!("../../../../../rulesets/economy/store/hirelings.json");
const COSMETIC_CATALOGUE_JSON: &[u8] = crate::content::store_cosmetics::DOCUMENT;
const PLATFORM_CATALOGUE_JSON: &[u8] =
    include_bytes!("../../../../../rulesets/economy/store/platform-catalogue.json");

const PLATFORM_PREDECESSORS_JSON: &[u8] =
    include_bytes!("../../../../../rulesets/economy/store/platform-predecessors.json");

fn platform_revision(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

static PLATFORM_REVISION: LazyLock<String> =
    LazyLock::new(|| platform_revision(PLATFORM_CATALOGUE_JSON));

static PLATFORM_PREDECESSORS: LazyLock<Vec<(String, serde_json::Value)>> = LazyLock::new(|| {
    serde_json::from_slice::<Vec<String>>(PLATFORM_PREDECESSORS_JSON)
        .into_iter()
        .flatten()
        .filter_map(|snapshot| {
            let document = serde_json::from_str(&snapshot).ok()?;
            Some((platform_revision(snapshot.as_bytes()), document))
        })
        .collect()
});

static PLATFORM_OFFERS: LazyLock<Option<serde_json::Value>> =
    LazyLock::new(|| serde_json::from_slice(PLATFORM_CATALOGUE_JSON).ok());

pub fn platform_unit_kind(revision: &str, offer_key: &str) -> Option<&'static str> {
    if platform_document(revision).is_none() {
        // Pre-Platform runtime catalogue revisions used ITEM for all grants,
        // including native outfit and mount unlocks.
        return Some("ITEM");
    }
    let units = platform_offer(revision, offer_key)?["units"].as_array()?;
    let kind = units.first()?["unit_kind"].as_str()?;
    (units.iter().all(|unit| unit["unit_kind"] == kind)
        && (units.len() == 1 || kind == "ITEM")
        && matches!(kind, "ITEM" | "COSMETIC" | "SERVICE"))
    .then_some(kind)
}

/// How many fulfilment units Platform issues for one offer. Older revisions had one each.
fn platform_unit_count(revision: &str, offer_key: &str) -> usize {
    platform_offer(revision, offer_key)
        .and_then(|offer| offer["units"].as_array())
        .map_or(1, Vec::len)
}

/// Every Platform catalogue this build knows, the active one first.
fn platform_documents() -> impl Iterator<Item = (&'static str, &'static serde_json::Value)> {
    PLATFORM_OFFERS
        .iter()
        .map(|document| (PLATFORM_REVISION.as_str(), document))
        .chain(
            PLATFORM_PREDECESSORS
                .iter()
                .map(|(revision, document)| (revision.as_str(), document)),
        )
}

pub fn platform_document(revision: &str) -> Option<&'static serde_json::Value> {
    platform_documents().find_map(|(known, document)| (known == revision).then_some(document))
}

fn platform_offer(revision: &str, offer_key: &str) -> Option<&'static serde_json::Value> {
    platform_document(revision)?["offers"]
        .as_array()?
        .iter()
        .find(|offer| offer["offer_key"] == offer_key)
}

/// The one unit the Platform catalogue of `revision` lists for `offer_key`.
pub fn platform_unit(revision: &str, offer_key: &str) -> Option<&'static serde_json::Value> {
    let [unit] = platform_offer(revision, offer_key)?["units"]
        .as_array()?
        .as_slice()
    else {
        return None;
    };
    Some(unit)
}

fn load_active_catalogue(bytes: &[u8]) -> Option<RuntimeCatalogue> {
    RuntimeCatalogue::from_json_with_revision(bytes, Some(&PLATFORM_REVISION))
}

static CATALOGUE: LazyLock<Option<RuntimeCatalogue>> =
    LazyLock::new(|| load_active_catalogue(ITEM_CATALOGUE_JSON));
static HIRELING_CATALOGUE: LazyLock<Option<RuntimeCatalogue>> =
    LazyLock::new(|| load_active_catalogue(HIRELING_CATALOGUE_JSON));
static COSMETIC_CATALOGUE: LazyLock<Option<RuntimeCatalogue>> =
    LazyLock::new(|| load_active_catalogue(COSMETIC_CATALOGUE_JSON));

static PREDECESSOR_CATALOGUES: LazyLock<Vec<Option<RuntimeCatalogue>>> = LazyLock::new(|| {
    [
        RuntimeCatalogue::from_json(include_bytes!(
            "../../../../../rulesets/economy/store/predecessors/catalogue.json"
        )),
        RuntimeCatalogue::from_json(include_bytes!(
            "../../../../../rulesets/economy/store/predecessors/cosmetics.json"
        )),
        RuntimeCatalogue::from_json(include_bytes!(
            "../../../../../rulesets/economy/store/predecessors/charged-catalogue.json"
        )),
        RuntimeCatalogue::from_json(COSMETIC_CATALOGUE_JSON),
        RuntimeCatalogue::from_json(HIRELING_CATALOGUE_JSON),
        #[cfg(any(test, feature = "test-support"))]
        RuntimeCatalogue::from_json(include_bytes!(
            "../../../dispatch/src/gameplay_transport/postgres_tests/support/store_retired_catalogue.json"
        )),
    ]
    .into_iter()
    .chain(
        PLATFORM_PREDECESSORS
            .iter()
            .map(|(revision, document)| RuntimeCatalogue::from_platform(document, revision)),
    )
    .collect()
});

#[cfg(any(test, feature = "test-support"))]
pub fn active_catalogue_revision() -> &'static str {
    &PLATFORM_REVISION
}

static BLESSING_CATALOGUE: LazyLock<Option<RuntimeCatalogue>> =
    LazyLock::new(RuntimeCatalogue::from_blessings);

/// Parses the Store catalogues, the retained ones included, before the node serves.
/// Login recovery reads all of them.
pub fn preload_content() {
    assert!(PLATFORM_OFFERS.is_some(), "invalid Platform catalogue");
    assert!(!PLATFORM_PREDECESSORS.is_empty(), "no retained catalogue");
    assert!(
        PREDECESSOR_CATALOGUES.iter().all(Option::is_some)
            && [
                &CATALOGUE,
                &HIRELING_CATALOGUE,
                &COSMETIC_CATALOGUE,
                &BLESSING_CATALOGUE,
            ]
            .into_iter()
            .all(|catalogue| catalogue.is_some()),
        "invalid Store catalogue"
    );
}

fn catalogue_for_key(key: &str) -> Option<&'static RuntimeCatalogue> {
    if key.starts_with(catalogue::BLESSING_OFFER_PREFIX) {
        BLESSING_CATALOGUE.as_ref()
    } else if crate::content::store_cosmetics::offer(key).is_some() {
        COSMETIC_CATALOGUE.as_ref()
    } else if key.starts_with("store:hireling:") {
        HIRELING_CATALOGUE.as_ref()
    } else {
        CATALOGUE.as_ref()
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static LOSE_INBOX_CLAIM_COMMIT_ACK: ();
    pub static FAIL_INBOX_CLAIM_INLINE_RECEIPT_READ: ();
}

pub const REJECTED: (CommandStatus, Vec<u8>) = (CommandStatus::Rejected, Vec::new());

pub fn refused(admitted: AdmittedSession, reason: RefusalDetail) -> (CommandStatus, Vec<u8>) {
    let selected = admitted.continuity.selected_capabilities;
    let mut payload = Vec::new();
    append_command_refusal_detail(&mut payload, &selected.to_vec(), reason);
    (CommandStatus::Rejected, payload)
}

pub async fn execute(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> (CommandStatus, Vec<u8>) {
    let selected = &admitted.continuity.selected_capabilities.to_vec();
    let reject = |reason| refused(admitted, reason);
    let encoded = match command_type {
        wire::cosmetic_tokens::BALANCE => {
            if !payload.is_empty()
                || !admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::cosmetic_tokens::CAPABILITY)
            {
                return REJECTED;
            }
            let Ok(fence) = look_fence(owner, admitted).await else {
                return REJECTED;
            };
            let Ok(balance) = owner
                .root
                .read_cosmetic_token_balance(owner.character, owner.holder, fence)
                .await
                .inspect_err(purchase_recovery::flag)
            else {
                return REJECTED;
            };
            Ok(balance.to_le_bytes().to_vec())
        }
        wire::cosmetic_tokens::PURCHASE => {
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::cosmetic_tokens::CAPABILITY)
            {
                return REJECTED;
            }
            let Some(result) = cosmetic_tokens::purchase(owner, admitted, payload).await else {
                return REJECTED;
            };
            wire::encode_purchase_result(&result)
        }
        wire::browse::COMMAND_TYPE | wire::browse::COMMAND_TYPE_RECENT => {
            let recent = command_type == wire::browse::COMMAND_TYPE_RECENT;
            if recent
                && !admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::browse::CAPABILITY_HOME_V1)
            {
                return REJECTED;
            }
            let Ok(query) = wire::browse::Query::decode(payload) else {
                return reject(RefusalDetail::InvalidRequest);
            };
            if recent && query.category != "featured" {
                return reject(RefusalDetail::InvalidRequest);
            }
            let mut page = match browse::execute(owner, admitted, &query, recent).await {
                Ok(page) => page,
                Err(reason) => return reject(reason),
            };
            if payload.starts_with(b"SBQ2") {
                for product in &mut page.products {
                    let Some(catalogue) = catalogue_for_key(&product.offer.offer_key) else {
                        return reject(RefusalDetail::CatalogueUnavailable);
                    };
                    let Some(offer) = catalogue.rules.offer(&product.offer.offer_key) else {
                        return reject(RefusalDetail::CatalogueUnavailable);
                    };
                    product.details = Some(browse::details(catalogue, offer, page.total));
                }
            }
            let encoded = page.encode();
            if encoded.is_ok()
                && !recent
                && query.cursor.is_empty()
                && let Some(active) = CATALOGUE.as_ref()
            {
                prey_retry::recover_on_open(owner, admitted).await;
                let _ = resume_removed_item(owner, admitted, active, command_id).await;
            }
            encoded
        }
        wire::browse::COMMAND_TYPE_BANNERS => {
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::browse::CAPABILITY_HOME_V1)
            {
                return REJECTED;
            }
            if !payload.is_empty() {
                return reject(RefusalDetail::InvalidRequest);
            }
            browse::banners().encode()
        }
        wire::COMMAND_TYPE_NAME_INPUT => {
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_NAME_INPUT_V1)
            {
                return REJECTED;
            }
            let Ok(name) = wire::decode_name_input(payload) else {
                return reject(RefusalDetail::InvalidRequest);
            };
            let valid =
                crate::domain::character_name::CharacterName::parse(name).is_ok_and(|name| {
                    crate::domain::character_name_policy::check_new_name(&name).is_ok()
                });
            Ok(vec![u8::from(valid)])
        }
        wire::COMMAND_TYPE_STORE_INBOX_CLAIM => {
            let query = if payload == wire::STORE_INBOX_QUERY {
                Some((None, false))
            } else {
                wire::decode_inbox_query(payload).map(|after| (after, true))
            };
            if let Some((after, paged)) = query {
                if admitted.controller.is_none() || admitted.item_fence.is_none() {
                    return reject(RefusalDetail::AuthorityChanged);
                }
                let Some(page) = Box::pin(inbox::project(owner, admitted, after)).await else {
                    return reject(RefusalDetail::Unavailable);
                };
                if paged {
                    wire::encode_inbox_page(&page)
                } else {
                    wire::encode_inbox_entries(&page.entries)
                }
            } else {
                let Ok(request) = wire::decode_inbox_claim_request(payload) else {
                    return reject(RefusalDetail::InvalidRequest);
                };
                if admitted.controller.is_none() || admitted.item_fence.is_none() {
                    return reject(RefusalDetail::AuthorityChanged);
                }
                let Ok(receipt) =
                    claim::execute(owner, admitted, command_id, request, payload).await
                else {
                    return reject(RefusalDetail::Unavailable);
                };
                wire::encode_claim_receipt(&receipt)
            }
        }
        wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE => {
            let Ok(request) = wire::decode_catalogue_request(payload) else {
                return reject(RefusalDetail::InvalidRequest);
            };
            if request.category == prey_v2::CATEGORY
                && let Some(page) = prey_v2::catalogue(owner, admitted, &request).await
            {
                return wire::encode_catalogue_page(&page)
                    .map_or(REJECTED, |bytes| (CommandStatus::Accepted, bytes));
            }
            let catalogue = if matches!(
                request.category.as_str(),
                "houses.hirelings" | "houses.hireling-dresses"
            ) {
                if !admitted.continuity.selected_capabilities.contains(
                    oteryn_protocol_oteryn::hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1,
                ) {
                    return REJECTED;
                }
                HIRELING_CATALOGUE.as_ref()
            } else if request.category == catalogue::BLESSING_CATEGORY {
                BLESSING_CATALOGUE.as_ref()
            } else if !request.category.starts_with("houses.")
                && wire::cosmetic_tokens::eligible(&request.category)
            {
                COSMETIC_CATALOGUE.as_ref()
            } else {
                CATALOGUE.as_ref()
            };
            let Some(catalogue) = catalogue else {
                return reject(RefusalDetail::CatalogueUnavailable);
            };
            // The legacy route treated the cursor as an arbitrary lexicographic lower bound.
            // An opted-in continuation must name an offer in the requested catalogue category.
            if command_refusal_detail_selected(selected)
                && !request.page_cursor.is_empty()
                && !catalogue
                    .rules
                    .offer(&request.page_cursor)
                    .is_some_and(|offer| offer.category == request.category)
            {
                return reject(RefusalDetail::InvalidCursor);
            }
            if admitted.controller.is_none() {
                return reject(RefusalDetail::AuthorityChanged);
            }
            let Some(mut page) = catalogue_page(owner, admitted, catalogue, &request).await else {
                return reject(RefusalDetail::Unavailable);
            };
            let Ok(encoded) = wire::encode_catalogue_page(&page) else {
                return reject(RefusalDetail::Unavailable);
            };
            if let Some(active) = CATALOGUE.as_ref() {
                if request.page_cursor.is_empty() {
                    prey_retry::recover_on_open(owner, admitted).await;
                }
                let _ = resume_removed_item(owner, admitted, active, command_id).await;
                // Recovery can change the commercial balance. Keep the validated page
                // if Platform cannot refresh it after recovery.
                if let Ok(Some(balance)) = catalogue_balance(owner, admitted).await {
                    page.total_coins = balance;
                    page.transferable_coins = balance;
                    return (
                        CommandStatus::Accepted,
                        wire::encode_catalogue_page(&page).unwrap_or(encoded),
                    );
                }
            }
            Ok(encoded)
        }
        wire::COMMAND_TYPE_STORE_PURCHASE => {
            return execute_with_catalogue(owner, admitted, command_id, payload, catalogue_for_key)
                .await;
        }
        wire::COMMAND_TYPE_STORE_HISTORY_PAGE => {
            let Ok(request) = wire::decode_coin_history_request(payload) else {
                return reject(RefusalDetail::InvalidRequest);
            };
            let Some(account) = admitted.controller.map(|controller| controller.account_id) else {
                return reject(RefusalDetail::AuthorityChanged);
            };
            let Some(platform) = owner.host.store() else {
                return reject(RefusalDetail::Unavailable);
            };
            let mut client = platform.lock().await;
            let Some(page) = coin_history::page(&mut client, &uuid_text(&account), &request).await
            else {
                return reject(RefusalDetail::Unavailable);
            };
            wire::encode_coin_history_page(&page)
        }
        wire::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE => {
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1)
            {
                return REJECTED;
            }
            let Ok((request, count_pages)) = wire::decode_purchase_history_request(payload) else {
                return reject(RefusalDetail::InvalidRequest);
            };
            let after = if request.page_cursor.is_empty() {
                None
            } else {
                let Some(cursor) = parse_history_cursor(&request.page_cursor) else {
                    return reject(RefusalDetail::InvalidCursor);
                };
                Some(cursor)
            };
            let Some(account) = admitted.controller.map(|controller| controller.account_id) else {
                return reject(RefusalDetail::AuthorityChanged);
            };
            // History is a display query. A failed read has a terminal refusal;
            // only holder contention needs to park and retry the command.
            let Ok(mut rows) = owner
                .root
                .store_purchase_history_projection(account, after, 33, count_pages)
                .await
                .inspect_err(|error| {
                    if let crate::durability::store::StoreDurabilityError::Unavailable(error) =
                        error
                    {
                        host::flag_checkout_ref(error);
                    }
                })
            else {
                return reject(RefusalDetail::Unavailable);
            };
            let next_page_cursor = if rows.len() == 33 {
                format_history_cursor(rows[31].purchased_at_ms, &rows[31].purchase_request_id)
            } else {
                String::new()
            };
            rows.truncate(32);
            let total_pages = if count_pages && after.is_none() && rows.is_empty() {
                Some(0)
            } else {
                rows.first().and_then(|row| row.total_pages)
            };
            wire::encode_history_page(&wire::StoreHistoryPage {
                total_pages,
                entries: rows
                    .into_iter()
                    .map(|row| wire::StoreHistoryEntry {
                        order_id: row.entry.order_id,
                        offer_key: row.entry.offer_key,
                        catalog_revision: row.entry.catalog_revision,
                        price: row.entry.price,
                        currency: row.entry.currency,
                        purchased_at_unix_ms: row.purchased_at_ms,
                    })
                    .collect(),
                next_page_cursor,
            })
        }
        _ => return REJECTED,
    };
    match encoded {
        Ok(bytes) => (CommandStatus::Accepted, bytes),
        Err(_)
            if matches!(
                command_type,
                wire::COMMAND_TYPE_STORE_PURCHASE
                    | wire::cosmetic_tokens::PURCHASE
                    | wire::cosmetic_tokens::BALANCE
            ) =>
        {
            REJECTED
        }
        Err(_) => reject(RefusalDetail::Unavailable),
    }
}

const TWIST_OF_FATE_OFFER: &str = "store:blessing:twist_of_fate";

async fn twist_of_fate_available(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
) -> Option<bool> {
    let fence = look_fence(owner, admitted).await.ok()?;
    if !matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        return Some(false);
    }
    owner
        .root
        .store_twist_of_fate_available(owner.character, owner.holder, fence)
        .await
        .inspect_err(purchase_recovery::flag_durable)
        .ok()
}

/// One page of a category, keyed after the cursor's offer key, with the Platform balances.
async fn catalogue_page(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    request: &wire::StoreCatalogueRequest,
) -> Option<wire::StoreCataloguePage> {
    let after = (!request.page_cursor.is_empty()).then_some(request.page_cursor.as_str());
    let mut rows = catalogue
        .rules
        .offers_in_category(&request.category, after, wire::MAX_STORE_PAGE_ENTRIES + 1)
        .ok()?;
    let next_page_cursor = if rows.len() > wire::MAX_STORE_PAGE_ENTRIES {
        rows.truncate(wire::MAX_STORE_PAGE_ENTRIES);
        rows.last()
            .map(|offer| offer.key.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let tier = services::visible_xp_tier(owner, admitted, catalogue).await;
    rows.retain(|row| {
        character_services::visible(&row.key, admitted) && catalogue.visible(&row.key, tier)
    });
    let reader = drinks::reader(owner, admitted).await;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay());
    rows.retain(|row| drinks::offered(native, catalogue, row, reader));
    if rows.iter().any(|row| row.key == TWIST_OF_FATE_OFFER)
        && !twist_of_fate_available(owner, admitted).await?
    {
        rows.retain(|row| row.key != TWIST_OF_FATE_OFFER);
    }
    if prey_v2::sells(owner, admitted).await {
        rows.retain(|row| !service_worker::prey_service(catalogue.rules.revision(), &row.key));
    }
    if request.category == "extras.extra-services" {
        rows.sort_by_key(|row| catalogue.offer_order(&row.key));
    }
    let total_coins = catalogue_balance(owner, admitted)
        .await
        .inspect_err(purchase_recovery::flag_protocol)
        .ok()??;
    Some(wire::StoreCataloguePage {
        catalog_revision: catalogue.rules.revision().to_owned(),
        offers: rows
            .into_iter()
            .map(|offer| wire::StoreOffer {
                offer_key: offer.key.clone(),
                title: catalogue.title(&offer.key).to_owned(),
                price: offer.price_coins,
                currency: currency_text(offer.currency).to_owned(),
            })
            .collect(),
        next_page_cursor,
        total_coins,
        transferable_coins: total_coins,
    })
}

async fn catalogue_balance(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
) -> Result<Option<u64>, ProtocolError> {
    let Some((controller, platform)) = admitted.controller.zip(owner.host.store()) else {
        return Ok(None);
    };
    let account = uuid_text(&controller.account_id);
    let mut client = platform.lock().await;
    let page = client.balance(&account).await?;
    let [balance] = page.balances.as_slice() else {
        return Ok(None);
    };
    if balance.currency != "COINS" {
        return Ok(None);
    }
    Ok(balance.available.parse().ok())
}

/// The Platform answer retained for a purchase request id, replayed on every retry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RetainedAnswer {
    result: String,
    order_id: Option<String>,
    operation_ids: Vec<String>,
}

impl RetainedAnswer {
    fn of(result: &PurchaseResult) -> Self {
        let (code, order_id, operation_ids) = match result {
            PurchaseResult::Accepted {
                order_id,
                operation_ids,
            } => ("ACCEPTED", Some(order_id.clone()), operation_ids.clone()),
            PurchaseResult::StaleQuote => ("STALE_QUOTE", None, Vec::new()),
            PurchaseResult::OfferUnavailable => ("OFFER_UNAVAILABLE", None, Vec::new()),
            PurchaseResult::PurchaseDisabled => ("PURCHASE_DISABLED", None, Vec::new()),
            PurchaseResult::InsufficientBalance => ("INSUFFICIENT_BALANCE", None, Vec::new()),
            PurchaseResult::AccountRestricted => ("ACCOUNT_RESTRICTED", None, Vec::new()),
        };
        Self {
            result: code.into(),
            order_id,
            operation_ids,
        }
    }

    fn code(&self) -> Option<wire::StorePurchaseCode> {
        Some(match self.result.as_str() {
            "ACCEPTED" => wire::StorePurchaseCode::Accepted,
            "STALE_QUOTE" => wire::StorePurchaseCode::StaleQuote,
            "OFFER_UNAVAILABLE" => wire::StorePurchaseCode::OfferUnavailable,
            "PURCHASE_DISABLED" => wire::StorePurchaseCode::PurchaseDisabled,
            "INSUFFICIENT_BALANCE" => wire::StorePurchaseCode::InsufficientBalance,
            "ACCOUNT_RESTRICTED" => wire::StorePurchaseCode::AccountRestricted,
            _ => return None,
        })
    }
}

fn refusal(code: wire::StorePurchaseCode) -> wire::StorePurchaseResult {
    wire::StorePurchaseResult {
        code,
        order_id: None,
        operation_id: None,
    }
}

/// InvalidInput is produced only by local purchase validation/encoding, before transport.
/// Retain a definite refusal so the normal answer path releases native reservations.
/// Every post-send error remains uncertain and must reconcile the original request id.
fn purchase_answer(answer: Result<PurchaseResult, ProtocolError>) -> Option<PurchaseResult> {
    match answer {
        Ok(answer) => Some(answer),
        Err(ProtocolError::InvalidInput) => Some(PurchaseResult::PurchaseDisabled),
        Err(error) => {
            // The player's purchase stays open: the log names what the Platform answered.
            host::operator_event(&format!("event=store_platform_unanswered error={error:?}"));
            None
        }
    }
}

/// A server quote mismatch never reaches Platform. Otherwise the first binding of the request id
/// is retained before the debit, and its answer is saved once: a retry with the same id returns
/// the saved answer and delivers again, idempotently per operation, never a second debit.
async fn purchase(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    command_id: u64,
    request: wire::StorePurchaseRequest,
    customization: Option<wire::StoreHirelingCustomization>,
) -> Option<wire::StorePurchaseResult> {
    let account = admitted.controller?.account_id;
    let fence = admitted.item_fence?;
    purchase_with_mode(
        owner.host.store_purchases(),
        async {
            owner
                .root
                .has_store_purchase_request(
                    request.purchase_request_id,
                    account,
                    *fence.character_id.as_bytes(),
                )
                .await
                .inspect_err(purchase_recovery::flag)
                .ok()
        },
        purchase_retained_or_new(
            owner,
            admitted,
            catalogue,
            command_id,
            &request,
            customization,
        ),
    )
    .await
}

/// A removed offer cannot be selected again. Opening the Store can finish its
/// exact retained purchase using the buyer's current fenced Inbox authority.
async fn resume_removed_item(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    active: &'static RuntimeCatalogue,
    command_id: u64,
) -> Option<()> {
    let account = crate::domain::AccountId::from_bytes(admitted.controller?.account_id).ok()?;
    let character = admitted.item_fence?.character_id;
    // The digest excludes the request ID. Only an ID returned by the journal is sent.
    let probe_id = rules::PurchaseRequestId::from_bytes(*account.as_bytes()).ok()?;
    let removed: Vec<_> = PREDECESSOR_CATALOGUES
        .iter()
        .flatten()
        .flat_map(|old| {
            old.entries().filter_map(move |offer| {
                if !matches!(offer.delivery, rules::DeliveryKind::Item { .. })
                    || active.rules.offer(&offer.key).is_some()
                {
                    return None;
                }
                let quote = rules::build_quote(
                    &old.rules,
                    &offer.key,
                    &rules::CharacterStoreView::default(),
                )
                .ok()?;
                let binding =
                    rules::PurchaseStoreOffer::from_quote(probe_id, account, character, quote);
                let digest = PurchaseRequest {
                    purchase_request_id: *probe_id.as_bytes(),
                    account_id: *account.as_bytes(),
                    character_id: *character.as_bytes(),
                    binding: binding.binding_digest().into(),
                }
                .binding_digest();
                Some((binding, digest))
            })
        })
        .collect();
    if removed.is_empty() {
        return Some(());
    }
    let candidates = owner
        .root
        .pending_store_item_purchases(
            *account.as_bytes(),
            *character.as_bytes(),
            *admitted.world_id.as_bytes(),
            removed.iter().map(|(_, digest)| digest.to_vec()).collect(),
            true,
        )
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?;
    for pending in candidates {
        if let Some((binding, _)) = removed
            .iter()
            .find(|(_, digest)| pending.binding_digest == *digest)
        {
            // Opening the Store waited for no save, but this purchase writes.
            if owner.host.stored_items_behind(&admitted.item_fence?).await {
                return None;
            }
            purchase(
                owner,
                admitted,
                active,
                command_id,
                wire::StorePurchaseRequest {
                    purchase_request_id: pending.purchase_id,
                    offer_key: binding.offer_key.clone(),
                    catalog_revision: binding.catalog_revision.clone(),
                    price: binding.price,
                    currency: currency_text(binding.currency).into(),
                    requested_name: None,
                },
                None,
            )
            .await?;
            break;
        }
    }
    Some(())
}

/// A new confirmation can resume an unfinished purchase for its buyer. Verify the
/// exact original quote and price before repeating a potentially unanswered debit.
fn retained_binding<'a>(
    active: &'a RuntimeCatalogue,
    confirmed: &rules::PurchaseStoreOffer,
    pending: &crate::durability::store::PendingStorePurchase,
) -> Option<(&'a RuntimeCatalogue, rules::PurchaseStoreOffer)> {
    let purchase_request_id = rules::PurchaseRequestId::from_bytes(pending.purchase_id).ok()?;
    let character_id = crate::domain::CharacterId::from_bytes(pending.character_id).ok()?;
    std::iter::once(active)
        .chain(PREDECESSOR_CATALOGUES.iter().flatten())
        .find_map(|catalogue| {
            let (binding, digest) =
                matching_quote_binding(catalogue, confirmed, purchase_request_id, character_id)?;
            (pending.binding_digest == digest).then_some((catalogue, binding))
        })
}

fn matching_quote_binding(
    catalogue: &RuntimeCatalogue,
    confirmed: &rules::PurchaseStoreOffer,
    purchase_request_id: rules::PurchaseRequestId,
    character_id: crate::domain::CharacterId,
) -> Option<(rules::PurchaseStoreOffer, [u8; 32])> {
    let quote = rules::build_quote(
        &catalogue.rules,
        &confirmed.offer_key,
        &rules::CharacterStoreView::default(),
    )
    .ok()?;
    if quote.price != confirmed.price || quote.currency != confirmed.currency {
        return None;
    }
    let binding = rules::PurchaseStoreOffer::from_quote(
        purchase_request_id,
        confirmed.account_id,
        character_id,
        quote,
    );
    let digest = PurchaseRequest {
        purchase_request_id: *purchase_request_id.as_bytes(),
        account_id: *confirmed.account_id.as_bytes(),
        character_id: *character_id.as_bytes(),
        binding: binding.binding_digest().into(),
    }
    .binding_digest();
    Some((binding, digest))
}

/// Legacy accepted journals have no history row to supply the offer. Match the
/// retained quote against the original buyer before deciding who can deliver it.
async fn pending_paid_item(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    catalogue: &RuntimeCatalogue,
    confirmed: &rules::PurchaseStoreOffer,
    world: [u8; 16],
) -> Result<
    Option<crate::durability::store::PendingStorePurchase>,
    crate::durability::store::StoreDurabilityError,
> {
    let account = *confirmed.account_id.as_bytes();
    if let Some(paid) = owner
        .root
        .pending_paid_store_item(account, confirmed.offer_key.clone(), world)
        .await?
    {
        return Ok(Some(paid));
    }
    let mut after = None;
    loop {
        let page = owner
            .root
            .pending_legacy_paid_store_items(account, world, after)
            .await?;
        let Some(last) = page.last() else {
            return Ok(None);
        };
        after = Some(last.purchase_id);
        if let Some(paid) = page
            .into_iter()
            .find(|pending| retained_binding(catalogue, confirmed, pending).is_some())
        {
            return Ok(Some(paid));
        }
    }
}

async fn purchase_retained_or_new(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    command_id: u64,
    request: &wire::StorePurchaseRequest,
    customization: Option<wire::StoreHirelingCustomization>,
) -> Option<wire::StorePurchaseResult> {
    let account = admitted.controller?.account_id;
    let fence = admitted.item_fence?;
    let Some(platform) = owner.host.store().cloned() else {
        return Some(refusal(wire::StorePurchaseCode::PurchaseDisabled));
    };
    if let Some(result) =
        service_session::repeated(owner, admitted, catalogue, request, customization.as_ref())
            .await?
    {
        service_session::first_prey_list(owner, admitted, &request.offer_key, &result).await;
        return Some(result);
    }
    // A retained Prey purchase may already have debited Platform under an older quote.
    // Resolve its reserved binding before applying today's catalogue to fresh requests.
    let prey_product = prey_retry::product(&request.offer_key);
    if let Some(product) = prey_product {
        // A replay passes the same request validation as a first purchase: Hireling
        // customization is inapplicable to a Prey offer (store-v1.md, field 6).
        if customization.is_some() {
            return None;
        }
        if let prey_retry::Resume::Completed(result) =
            prey_retry::resume(owner, &platform, admitted, request, product).await?
        {
            return Some(result);
        }
        if catalogue.rules.offer(&request.offer_key).is_none()
            || (product == PreyStoreProduct::PermanentSlot && !owner.host.prey_available())
        {
            return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
        }
    }
    // The same goods are on sale through Prey v2 in this World. A purchase that was
    // already sent still finishes.
    if service_worker::prey_service(&request.catalog_revision, &request.offer_key)
        && prey_v2::sells(owner, admitted).await
        && !owner
            .root
            .has_store_purchase_request(
                request.purchase_request_id,
                account,
                *fence.character_id.as_bytes(),
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?
    {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    }
    let stale_quote = catalogue.rules.revision() != request.catalog_revision;
    let removed_offer = stale_quote && catalogue.rules.offer(&request.offer_key).is_none();
    let retained = if stale_quote {
        PREDECESSOR_CATALOGUES.iter().flatten().find(|old| {
            old.rules.revision() == request.catalog_revision
                && old.rules.offer(&request.offer_key).is_some()
        })
    } else {
        Some(catalogue)
    };
    let Some(catalogue) = retained else {
        // A request that the journal holds may be paid. It is no stale quote.
        let held = owner
            .root
            .has_store_purchase_request(
                request.purchase_request_id,
                account,
                *fence.character_id.as_bytes(),
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?;
        if !held {
            return Some(refusal(wire::StorePurchaseCode::StaleQuote));
        }
        // Only a refusal of Platform is final here: nothing was debited.
        let confirmed = rules::PurchaseStoreOffer {
            purchase_request_id: rules::PurchaseRequestId::from_bytes(request.purchase_request_id)
                .ok()?,
            account_id: crate::domain::AccountId::from_bytes(account).ok()?,
            character_id: fence.character_id,
            offer_key: request.offer_key.clone(),
            catalog_revision: request.catalog_revision.clone(),
            price: request.price,
            currency: rules::CurrencyKind::TibiaCoin,
        };
        let saved = owner
            .root
            .read_store_purchase_answer(PurchaseRequest {
                purchase_request_id: request.purchase_request_id,
                account_id: account,
                character_id: *fence.character_id.as_bytes(),
                binding: confirmed.binding_digest().into(),
            })
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()??;
        let code = serde_json::from_slice::<RetainedAnswer>(&saved)
            .ok()?
            .code()?;
        return (code != wire::StorePurchaseCode::Accepted).then(|| refusal(code));
    };
    let cosmetic = crate::content::store_cosmetics::offer(&request.offer_key);
    if let Some(offer) = cosmetic {
        let native = owner.active_generation?.native_gameplay()?.cosmetics()?;
        if !crate::content::store_cosmetics::compatible(native, offer) {
            return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
        }
    }
    let character_service =
        match character_services::action(request, admitted, customization.is_some()) {
            Ok(action) => action,
            Err(code) => return Some(refusal(code)),
        };
    let hireling_action = if let Some(offer) = catalogue.hireling(&request.offer_key) {
        if !admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1,
        ) {
            return None;
        }
        let Some(action) = hireling::action(offer, customization.as_ref()) else {
            return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
        };
        Some(action)
    } else {
        if customization.is_some() {
            return None;
        }
        None
    };
    let Ok(quote) = rules::build_quote(
        &catalogue.rules,
        &request.offer_key,
        &rules::CharacterStoreView::default(),
    ) else {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    };
    if request.catalog_revision != quote.catalog_revision
        || request.price != quote.price
        || request.currency != currency_text(quote.currency)
    {
        return Some(refusal(wire::StorePurchaseCode::StaleQuote));
    }
    let platform_currency = match platform_currency(quote.currency) {
        Ok(currency) => currency,
        Err(code) => return Some(refusal(code)),
    };
    let id = rules::PurchaseRequestId::from_bytes(request.purchase_request_id).ok()?;
    let confirmed = rules::PurchaseStoreOffer::from_quote(
        id,
        crate::domain::AccountId::from_bytes(account).ok()?,
        fence.character_id,
        quote,
    );
    let ordinary_item = matches!(
        &catalogue.rules.offer(&request.offer_key)?.delivery,
        rules::DeliveryKind::Item { .. }
    );
    let mut retained_request = false;
    let (catalogue, binding, pending) = if cosmetic.is_some() || ordinary_item || stale_quote {
        #[cfg(any(test, feature = "test-support"))]
        probe_store_lookup().await;
        retained_request = owner
            .root
            .has_store_purchase_request(
                request.purchase_request_id,
                account,
                *fence.character_id.as_bytes(),
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?;

        let retry = PurchaseRequest {
            purchase_request_id: request.purchase_request_id,
            account_id: account,
            character_id: *fence.character_id.as_bytes(),
            binding: confirmed.binding_digest().into(),
        };
        let pending = owner
            .root
            .read_store_purchase_retry(retry.clone())
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?;
        let pending = if pending.is_none() && !retained_request {
            if ordinary_item {
                let world = *admitted.world_id.as_bytes();
                let paid = pending_paid_item(owner, catalogue, &confirmed, world)
                    .await
                    .inspect_err(purchase_recovery::flag)
                    .ok()?;
                if paid.is_some() {
                    paid
                } else {
                    let legacy = if removed_offer {
                        vec![retry.binding_digest().to_vec()]
                    } else if stale_quote {
                        Vec::new()
                    } else {
                        std::iter::once(catalogue)
                            .chain(PREDECESSOR_CATALOGUES.iter().flatten())
                            .filter_map(|old| {
                                matching_quote_binding(old, &confirmed, id, fence.character_id)
                            })
                            .map(|(_, digest)| digest.to_vec())
                            .collect()
                    };
                    owner
                        .root
                        .pending_store_item_purchases(
                            account,
                            *fence.character_id.as_bytes(),
                            world,
                            legacy,
                            false,
                        )
                        .await
                        .inspect_err(purchase_recovery::flag)
                        .ok()?
                        .into_iter()
                        .find(|candidate| {
                            retained_binding(catalogue, &confirmed, candidate).is_some()
                        })
                }
            } else if cosmetic.is_some() {
                owner
                    .root
                    .pending_store_cosmetic_purchase(
                        account,
                        *fence.character_id.as_bytes(),
                        request.offer_key.clone(),
                    )
                    .await
                    .inspect_err(purchase_recovery::flag)
                    .ok()?
            } else {
                None
            }
        } else {
            pending
        };
        if let Some(pending) = pending {
            if pending.character_id != *fence.character_id.as_bytes()
                || (ordinary_item && pending.world_id != *admitted.world_id.as_bytes())
            {
                return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
            }
            let Some((catalogue, binding)) = retained_binding(catalogue, &confirmed, &pending)
            else {
                return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
            };
            let current = gameplay_fence(owner, admitted).await?;
            // The retry link and its request row share this transaction.
            purchase_recovery::journal(&retry, false);
            owner
                .root
                .record_store_purchase_retry(
                    owner.character,
                    owner.holder,
                    current,
                    retry,
                    pending.purchase_id,
                    pending.world_id,
                )
                .await
                .inspect_err(purchase_recovery::flag)
                .ok()?;
            (catalogue, binding, Some(pending))
        } else {
            (catalogue, confirmed, None)
        }
    } else {
        (catalogue, confirmed, None)
    };
    if stale_quote && !retained_request && pending.is_none() {
        return Some(refusal(wire::StorePurchaseCode::StaleQuote));
    }
    let purchase_world = pending
        .as_ref()
        .map_or(*admitted.world_id.as_bytes(), |pending| pending.world_id);
    let character_id = *binding.character_id.as_bytes();
    let service = catalogue.service(&binding.offer_key);
    let unit_kind = match service {
        Some(service) => services::platform_unit(service, &binding)?.0,
        None => platform_unit_kind(catalogue.rules.revision(), &binding.offer_key)?,
    };
    let mut journal = PurchaseRequest {
        purchase_request_id: *binding.purchase_request_id.as_bytes(),
        account_id: account,
        character_id,
        binding: if let Some(action) = &character_service {
            character_services::request_binding(binding.binding_digest(), action)?
        } else {
            hireling::request_binding(binding.binding_digest(), hireling_action.as_ref())?
        },
    };
    purchase_recovery::journal(&journal, false);
    if hireling_purchase_scope_refused(owner, admitted, &journal, hireling_action.is_some()).await?
    {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    }
    let twist_of_fate = binding.offer_key == TWIST_OF_FATE_OFFER;
    let delivery = &catalogue.rules.offer(&binding.offer_key)?.delivery;
    if let Some(product) = prey_product
        && !matches!(delivery, rules::DeliveryKind::Unlock { unlock_key } if unlock_key == product.entitlement())
    {
        return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
    }
    let charm_expansion = matches!(
        &catalogue.rules.offer(&binding.offer_key)?.delivery,
        rules::DeliveryKind::Unlock { unlock_key } if unlock_key == catalogue::CHARM_EXPANSION_UNLOCK
    );
    let hireling_purchase = hireling_action
        .as_ref()
        .map(|action| HirelingStorePurchase {
            purchase_request_id: request.purchase_request_id,
            origin_channel: *admitted.channel_id.as_bytes(),
            action: action.clone(),
        });
    // Capture the controller before calling Platform. Its session fence is
    // checked again by the transaction that keeps the answer or releases a hold.
    let service_fence = if service.is_some()
        || character_service.is_some()
        || prey_product.is_some()
        || charm_expansion
        || twist_of_fate
    {
        Some(gameplay_fence(owner, admitted).await?)
    } else {
        None
    };
    // Platform binds the original World in its idempotent request. Delivery
    // still uses the current admitted World for the Character entitlement.
    let mut checkout_world = purchase_world;
    let request_state = if let Some(effect) = service {
        let Some(state) = services::reserve(owner, service_fence?, journal.clone(), effect)
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?
        else {
            return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
        };
        state
    } else if twist_of_fate {
        use crate::durability::store::TwistOfFateCheckout;
        match owner
            .root
            .prepare_store_twist_of_fate_checkout(
                owner.character,
                owner.holder,
                service_fence?,
                journal.clone(),
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?
        {
            TwistOfFateCheckout::Unavailable | TwistOfFateCheckout::UnresolvedLegacy => {
                // A reply-only refusal clears the client confirmation and preserves
                // any legacy journal and hold for reconciliation.
                return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
            }
            TwistOfFateCheckout::Sent(world) => {
                checkout_world = world;
                PurchaseRequestState::Sent
            }
            TwistOfFateCheckout::Answered(bytes) => PurchaseRequestState::Answered(bytes),
        }
    } else if let Some(action) = character_service.as_ref() {
        let current = service_fence?;
        match owner
            .root
            .reserve_store_character_service(
                owner.character,
                owner.holder,
                journal.clone(),
                action.clone(),
                current,
            )
            .await
        {
            Ok((original, state)) => {
                purchase_recovery::journal(&original, false);
                journal = original;
                state
            }
            Err(crate::durability::store::StoreDurabilityError::CharacterServiceRefused(_)) => {
                return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
            }
            Err(error) => {
                purchase_recovery::flag(&error);
                return None;
            }
        }
    } else if let Some(action) = hireling_action {
        let current = gameplay_fence(owner, admitted).await?;
        let weights = if matches!(&action, HirelingStoreAction::Hire { .. }) {
            owner
                .active_generation
                .and_then(|g| g.native_gameplay())
                .map(|native| host::NativeInboxItemWeights::new(native, owner))
        } else {
            None
        };
        let Some(state) = owner
            .root
            .reserve_hireling_store_purchase(
                owner.character,
                owner.holder,
                journal.clone(),
                action,
                current,
                *admitted.channel_id.as_bytes(),
                weights
                    .as_ref()
                    .map(|w| w as &dyn crate::durability::item_transfer::ItemWeightLookup),
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?
        else {
            return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
        };
        state
    } else if let rules::DeliveryKind::Item { .. } = delivery {
        if let Some(answer) = owner
            .root
            .read_store_purchase_answer(journal.clone())
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?
        {
            PurchaseRequestState::Answered(answer)
        } else {
            let current = gameplay_fence(owner, admitted).await?;
            if !matches!(
                current.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Channel { .. }
            ) {
                return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
            }
            let native = owner.active_generation?.native_gameplay()?;
            let weights = host::NativeInboxItemWeights::new(native, owner);
            let units = catalogue
                .item_units(&binding.offer_key)
                .iter()
                .map(|unit| (unit.delivered(&binding.offer_key).0, u32::from(unit.count)))
                .collect();
            let Some(state) = owner
                .root
                .reserve_store_item_purchase(
                    owner.character,
                    owner.holder,
                    current,
                    journal.clone(),
                    units,
                    &weights,
                )
                .await
                .inspect_err(purchase_recovery::flag)
                .ok()?
            else {
                return Some(refusal(wire::StorePurchaseCode::OfferUnavailable));
            };
            state
        }
    } else if let Some(answer) = owner
        .root
        .read_store_purchase_answer(journal.clone())
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?
    {
        PurchaseRequestState::Answered(answer)
    } else {
        let current = gameplay_fence(owner, admitted).await?;
        owner
            .root
            .record_purchase_checkout(
                owner.character,
                owner.holder,
                current,
                journal.clone(),
                checkout_world,
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?
    };
    let saved = match request_state {
        PurchaseRequestState::Answered(saved) => saved,
        PurchaseRequestState::Sent => {
            // The session that sends the request is the one that may keep its answer.
            let answer_fence = match service_fence {
                Some(fence) => fence,
                None => gameplay_fence(owner, admitted).await?,
            };
            let reserved = if cosmetic.is_some() {
                let fence = answer_fence;
                let content = owner
                    .active_generation?
                    .native_gameplay()?
                    .cosmetics()?
                    .clone();
                pending.is_some()
                    || owner
                        .root
                        .reserve_store_cosmetic(
                            owner.character,
                            owner.holder,
                            fence,
                            journal.clone(),
                            request.offer_key.clone(),
                            content,
                        )
                        .await
                        .inspect_err(purchase_recovery::flag)
                        .ok()?
            } else if let Some(product) = prey_product {
                let fence = service_fence?;
                owner
                    .root
                    .reserve_prey_store_purchase(
                        owner.character,
                        owner.holder,
                        fence,
                        journal.clone(),
                        product,
                    )
                    .await
                    .inspect_err(purchase_recovery::flag)
                    .ok()?
            } else if charm_expansion {
                let fence = service_fence?;
                owner
                    .root
                    .reserve_charm_expansion_purchase(
                        owner.character,
                        owner.holder,
                        fence,
                        journal.clone(),
                    )
                    .await
                    .inspect_err(purchase_recovery::flag)
                    .ok()?
            } else {
                true
            };
            let answer = if reserved {
                request_platform_purchase(
                    owner,
                    &platform,
                    &binding,
                    &journal,
                    checkout_world,
                    platform_currency,
                    unit_kind,
                )
                .await?
            } else {
                PurchaseResult::OfferUnavailable
            };
            retain_platform_answer(owner, &binding, &journal, &answer, answer_fence)
                .await
                .ok()?
        }
    };
    let answer: RetainedAnswer = serde_json::from_slice(&saved).ok()?;
    let code = answer.code()?;
    if code != wire::StorePurchaseCode::Accepted {
        if service.is_some() {
            services::release(owner, service_fence?, journal)
                .await
                .ok()?;
        } else if cosmetic.is_some() {
            let fence = gameplay_fence(owner, admitted).await?;
            owner
                .root
                .release_store_cosmetic(owner.character, owner.holder, fence, journal)
                .await
                .inspect_err(purchase_recovery::flag)
                .ok()?;
        } else if let Some(product) = prey_product {
            owner
                .root
                .release_refused_prey_store_purchase(
                    owner.character,
                    owner.holder,
                    service_fence?,
                    journal,
                    product,
                )
                .await
                .inspect_err(purchase_recovery::flag)
                .ok()?;
        } else if charm_expansion {
            owner
                .root
                .release_refused_charm_expansion_purchase(
                    owner.character,
                    owner.holder,
                    service_fence?,
                    journal,
                )
                .await
                .inspect_err(purchase_recovery::flag)
                .ok()?;
        }
        return Some(refusal(code));
    }
    // A retained accepted answer proves this exact purchase already issued,
    // even when this stream did not need to repeat the Platform request.
    purchase_recovery::platform(
        &binding,
        &journal,
        checkout_world,
        platform_currency,
        unit_kind,
    );
    purchase_recovery::platform_sent();
    if unit_kind == service_session::UNIT_KIND {
        return service_session::settle(
            owner,
            admitted,
            &platform,
            &binding,
            service_session::ids(&answer)?,
        )
        .await;
    }
    if prey_product.is_some()
        || charm_expansion
        || binding
            .offer_key
            .starts_with(catalogue::BLESSING_OFFER_PREFIX)
    {
        // Each of these offers has exactly one effect, so validate the retained order
        // before committing its entitlement.
        prey_retry::delivery_ids(&answer)?;
    }
    if let Some(effect) = service {
        services::deliver(
            owner,
            &platform,
            admitted,
            &binding,
            journal,
            effect,
            (prey_retry::delivery_ids(&answer)?, command_id),
        )
        .await?;
    } else if let Some(action) = character_service.as_ref() {
        if let Err(code) = character_services::fulfil(
            owner,
            admitted,
            &binding,
            journal,
            purchase_world,
            &answer,
            action,
        )
        .await?
        {
            return Some(refusal(code));
        }
    } else {
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
        if hireling_purchase.is_some() && answer.operation_ids.len() != 1 {
            return None;
        }
        // Every unit gets its turn: one that waits must not hold back the others. The
        // purchase stays open until all are delivered, and a repeat skips finished units.
        let mut all_delivered = true;
        for (position, operation) in answer.operation_ids.iter().enumerate() {
            let command = if position == 0 {
                command
            } else {
                unit_command(command, &uuid_bytes(operation)?)?
            };
            let delivered = if let Some(product) = prey_product {
                prey_retry::deliver(owner, &platform, admitted, &binding, operation, product).await
            } else {
                deliver(
                    owner,
                    &platform,
                    admitted,
                    catalogue,
                    &binding,
                    command,
                    operation,
                    hireling_purchase.as_ref(),
                    purchase_world,
                )
                .await
            };
            all_delivered &= delivered.is_some();
        }
        if !all_delivered {
            return None;
        }
    }
    Some(wire::StorePurchaseResult {
        code,
        order_id: Some(uuid_bytes(answer.order_id.as_deref()?)?),
        operation_id: Some(uuid_bytes(answer.operation_ids.first()?)?),
    })
}

async fn hireling_purchase_scope_refused(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    journal: &PurchaseRequest,
    hireling: bool,
) -> Option<bool> {
    if hireling
        || matches!(
            admitted.item_fence?.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        )
    {
        return Some(false);
    }
    Some(
        !owner
            .root
            .has_store_purchase_request(
                journal.purchase_request_id,
                journal.account_id,
                journal.character_id,
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .ok()?,
    )
}

/// A repeat names the World of the first request to Platform again. `world` is used
/// only when the retained request has none.
async fn request_platform_purchase(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    binding: &rules::PurchaseStoreOffer,
    journal: &PurchaseRequest,
    world: [u8; 16],
    currency: &str,
    unit_kind: &str,
) -> Option<PurchaseResult> {
    purchase_recovery::platform(binding, journal, world, currency, unit_kind);
    if service_session::in_conflict(unit_kind, &journal.purchase_request_id) {
        return None;
    }
    let world = owner
        .root
        .store_checkout_world(journal.purchase_request_id)
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?
        .unwrap_or(world);
    // Platform calls need no holder, so a waiting purchase keeps no place reserved meanwhile.
    let answer = owner
        .root
        .without_holder_reservation(async {
            let mut client = platform.lock().await;
            purchase_recovery::platform_sent();
            client
                .purchase_units(
                    &PurchaseStoreOffer {
                        purchase_request_id: uuid_text(&journal.purchase_request_id),
                        account_id: uuid_text(&journal.account_id),
                        character_id: uuid_text(&journal.character_id),
                        offer_key: binding.offer_key.clone(),
                        catalog_revision: binding.catalog_revision.clone(),
                        unit_price: binding.price.to_string(),
                        world_id: uuid_text(&world),
                        quantity: 1,
                        currency: currency.into(),
                    },
                    unit_kind,
                    platform_unit_count(&binding.catalog_revision, &binding.offer_key),
                )
                .await
        })
        .await;
    if unit_kind == service_session::UNIT_KIND && answer == Err(ProtocolError::Conflict) {
        return service_session::conflict(journal.purchase_request_id);
    }
    purchase_answer(answer)
}

// Test barriers expose scheduling only; holder and PostgreSQL reads still fail naturally.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct StoreRedispatchProbe {
    pub answer_issued: tokio::sync::Notify,
    pub continue_answer: tokio::sync::Notify,
    pub answer_refused: tokio::sync::Notify,
    pub continue_refused: tokio::sync::Notify,
    pub retry_fence: tokio::sync::Notify,
    pub continue_fence: tokio::sync::Notify,
    armed: std::sync::atomic::AtomicBool,
}
#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STORE_REDISPATCH_PROBE: Arc<StoreRedispatchProbe>;
}

async fn retain_platform_answer(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    binding: &rules::PurchaseStoreOffer,
    journal: &PurchaseRequest,
    answer: &PurchaseResult,
    fence: CurrentCharacterGameplayFence,
) -> Result<Vec<u8>, crate::durability::store::StoreDurabilityError> {
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(probe) = STORE_REDISPATCH_PROBE.try_with(Arc::clone)
        && !probe.armed.swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        probe.answer_issued.notify_one();
        probe.continue_answer.notified().await;
    }
    let history = match answer {
        PurchaseResult::Accepted { order_id, .. } => {
            uuid_bytes(order_id).map(|order_id| StorePurchaseHistoryEntry {
                order_id,
                offer_key: binding.offer_key.clone(),
                catalog_revision: binding.catalog_revision.clone(),
                price: binding.price,
                currency: currency_text(binding.currency).into(),
            })
        }
        _ => None,
    };
    let bytes = serde_json::to_vec(&RetainedAnswer::of(answer)).map_err(|_| {
        crate::durability::store::StoreDurabilityError::Unavailable(
            crate::durability::DurabilityError::InvalidStoredState,
        )
    })?;
    let write = async {
        owner
            .root
            .record_fenced_store_answer_with_history(
                owner.character,
                owner.holder,
                fence,
                journal.clone(),
                bytes,
                history,
            )
            .await
            .inspect_err(purchase_recovery::flag)
    };
    #[cfg(any(test, feature = "test-support"))]
    if purchase_recovery::STALL_ANSWER_WRITE
        .try_with(|()| ())
        .is_ok()
    {
        let (result, stalled) = crate::durability::with_stalled_commit_response(write).await;
        assert!(stalled, "the real answer writer must reach COMMIT");
        return result;
    }
    let result = write.await;
    #[cfg(any(test, feature = "test-support"))]
    if matches!(&result, Err(crate::durability::store::StoreDurabilityError::Unavailable(error))
        if error.holder_busy().is_some())
        && let Ok(probe) = STORE_REDISPATCH_PROBE.try_with(Arc::clone)
    {
        probe.answer_refused.notify_one();
        probe.continue_refused.notified().await;
    }
    result
}

/// The native mint admits one Inbox write per command. Further units of a purchase write under
/// their own id, the same for every repeat of the client command. The high bit keeps it
/// apart from client command sequences.
fn unit_command(command: CommandRef, operation: &[u8; 16]) -> Option<CommandRef> {
    let digest: [u8; 32] = Sha256::new()
        .chain_update(b"oteryn:store-unit-command:v1\0")
        .chain_update(operation)
        .chain_update(command.command_id().get().to_be_bytes())
        .finalize()
        .into();
    let mut raw = [0; 8];
    raw.copy_from_slice(&digest[..8]);
    let id = CommandId::new(u64::from_be_bytes(raw) | 1 << 63).ok()?;
    Some(CommandRef::new(command.game_session_id(), id))
}

/// Read the Platform intent and apply its effect under the current gameplay fence.
/// Already fulfilled operations replay their receipt for publication to Platform.
#[allow(
    clippy::too_many_arguments,
    reason = "the existing Store delivery owner receives the optional immutable Hireling reservation"
)]
async fn deliver(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    binding: &rules::PurchaseStoreOffer,
    command: CommandRef,
    operation: &str,
    purchase: Option<&HirelingStorePurchase>,
    world_id: [u8; 16],
) -> Option<()> {
    let operation_id = uuid_bytes(operation)?;
    if retained_delivery(owner, binding, operation, world_id).await? {
        return Some(());
    }
    let intent = delivery_intent(owner, platform, binding, operation).await?;
    let account = *binding.account_id.as_bytes();
    let character_id = *binding.character_id.as_bytes();
    if let Some(purchase) =
        purchase.filter(|p| !matches!(p.action, HirelingStoreAction::Hire { .. }))
    {
        let fence = gameplay_fence(owner, admitted).await?;
        let plan = HirelingServiceDeliveryPlan {
            identity: DeliveryIdentity {
                account_id: account,
                character_id,
                world_id,
                fulfilment_unit_id: intent.entitlement_id.clone(),
            },
            command,
            purchase: purchase.clone(),
        };
        let receipt = owner
            .root
            .apply_store_hireling_service(owner.character, owner.holder, operation_id, plan, fence)
            .await
            .inspect_err(purchase_recovery::delivery_failure)
            .ok()?;
        publish(owner, platform, operation_id, &intent, &receipt).await?;
        return Some(());
    }
    let effects = rules::plan_delivery(
        &catalogue.rules,
        &rules::DeliveryIntent {
            operation_id: rules::OperationId(operation_id),
            account_id: binding.account_id,
            character_id: binding.character_id,
            world_id: crate::domain::WorldId::from_bytes(world_id).ok()?,
            fulfilment_unit_id: intent.entitlement_id.clone(),
            offer_key: intent.offer_key.clone()?,
            catalog_revision: intent.catalog_revision.clone()?,
            quantity: 1,
        },
        &rules::CharacterStoreView::default(),
    )
    .ok()?;
    if let [rules::DeliveryEffect::GrantUnlock { unlock_key }] = effects.as_slice() {
        let receipt = if unlock_key == catalogue::CHARM_EXPANSION_UNLOCK {
            let fence = gameplay_fence(owner, admitted).await?;
            owner
                .root
                .grant_charm_expansion(
                    owner.character,
                    owner.holder,
                    fence,
                    operation_id,
                    DeliveryIdentity {
                        account_id: account,
                        character_id,
                        world_id,
                        fulfilment_unit_id: intent.entitlement_id.clone(),
                    },
                )
                .await
                .inspect_err(purchase_recovery::delivery_failure)
                .ok()?
        } else if let Some(blessing_key) = catalogue::blessing_storage_key(unlock_key) {
            let fence = gameplay_fence(owner, admitted).await?;
            owner
                .root
                .grant_store_blessing(
                    owner.character,
                    owner.holder,
                    fence,
                    StoreBlessingDelivery {
                        operation_id,
                        purchase_request_id: *binding.purchase_request_id.as_bytes(),
                        identity: DeliveryIdentity {
                            account_id: account,
                            character_id,
                            world_id,
                            fulfilment_unit_id: intent.entitlement_id.clone(),
                        },
                        blessing_key: blessing_key.to_owned(),
                    },
                )
                .await
                .inspect_err(purchase_recovery::delivery_failure)
                .ok()?
        } else {
            let offer = crate::content::store_cosmetics::offer(&binding.offer_key)?;
            let native = owner.active_generation?.native_gameplay()?.cosmetics()?;
            if !crate::content::store_cosmetics::compatible(native, offer) {
                return None;
            }
            let fence = gameplay_fence(owner, admitted).await?;
            owner
                .root
                .grant_store_cosmetic(
                    owner.character,
                    owner.holder,
                    fence,
                    operation_id,
                    DeliveryIdentity {
                        account_id: account,
                        character_id,
                        world_id,
                        fulfilment_unit_id: intent.entitlement_id.clone(),
                    },
                    *binding.purchase_request_id.as_bytes(),
                    binding.offer_key.clone(),
                )
                .await
                .inspect_err(purchase_recovery::delivery_failure)
                .ok()?
        };
        return publish(owner, platform, operation_id, &intent, &receipt).await;
    }
    if purchase.is_none()
        && !matches!(
            effects.as_slice(),
            [rules::DeliveryEffect::MintStoreInbox { .. }]
        )
    {
        return None;
    }
    // Platform names the unit of this operation; the admitted offer must list the same stack.
    let quantity = intent.quantity?;
    let unit = match catalogue.item_units(&binding.offer_key) {
        [unit] => (unit.count == quantity).then_some(unit),
        units => units.iter().find(|unit| {
            intent.grant_key.as_deref() == Some(unit.key.as_str()) && unit.count == quantity
        }),
    }?;
    let copies = catalogue
        .item_units(&binding.offer_key)
        .iter()
        .filter(|listed| *listed == unit)
        .count();
    let (definition, furniture) = unit.delivered(&binding.offer_key);
    let native = owner.active_generation?.native_gameplay()?;
    let item = if matches!(
        purchase.map(|p| &p.action),
        Some(HirelingStoreAction::Hire { .. })
    ) {
        generation_inbox_item_facts(native, &definition).ok()?
    } else {
        generation_item_facts(native, &definition).ok()?
    };
    let fence = gameplay_fence(owner, admitted).await?;
    let plan = DeliveryPlan {
        account_id: account,
        character_id,
        world_id,
        fulfilment_unit_id: intent.entitlement_id.clone(),
        item_instance_id: item_instance_id(&operation_id),
        purchase_request_id: Some(*binding.purchase_request_id.as_bytes()),
        command,
        furniture,
        listed_copies: u16::try_from(copies).ok()?,
        mint: RewardClaimInboxMintRequest {
            claim: TypedDefinitionRef {
                family: "StoreOffer".into(),
                production_key: binding.offer_key.clone(),
                revision_ref: binding.catalog_revision.clone(),
            },
            content_revision: binding.catalog_revision.clone(),
            ruleset_revision: "store-v1".into(),
            sim_revision: "store-v1".into(),
            outputs: vec![RewardClaimInboxMintOutput {
                source_line: 0,
                quantity: u32::from(unit.count),
                key_number: None,
                item,
            }],
        },
    };
    let receipt = if let Some(purchase) = purchase {
        owner
            .root
            .apply_store_hireling_delivery(
                owner.character,
                owner.holder,
                operation_id,
                plan,
                fence,
                purchase.clone(),
            )
            .await
            .inspect_err(purchase_recovery::delivery_failure)
            .ok()?
    } else {
        owner
            .root
            .apply_store_delivery(owner.character, owner.holder, operation_id, plan, fence)
            .await
            .inspect_err(purchase_recovery::delivery_failure)
            .ok()?
    };
    publish(owner, platform, operation_id, &intent, &receipt).await
}

/// A local terminal decision takes precedence over live Platform reads.
async fn retained_delivery(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    binding: &rules::PurchaseStoreOffer,
    operation: &str,
    world: [u8; 16],
) -> Option<bool> {
    let operation_id = uuid_bytes(operation)?;
    if let Some(receipt) = owner
        .root
        .read_retained_store_delivery(operation_id)
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?
    {
        return (receipt.operation_id == operation
            && receipt.account_id == uuid_text(binding.account_id.as_bytes())
            && receipt.character_id == uuid_text(binding.character_id.as_bytes())
            && receipt.world_id == uuid_text(&world)
            && receipt.result == "COMMITTED")
            .then_some(true);
    }
    if owner
        .root
        .has_store_restore_conflict(operation_id)
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?
    {
        purchase_recovery::restore_conflict();
        return None;
    }
    Some(false)
}

async fn delivery_intent(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    binding: &rules::PurchaseStoreOffer,
    operation: &str,
) -> Option<crate::native_admission_source::store::DeliveryIntent> {
    let operation_id = uuid_bytes(operation)?;
    if owner
        .root
        .has_store_restore_conflict(operation_id)
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?
    {
        purchase_recovery::restore_conflict();
        return None;
    }
    let intent = owner
        .root
        .without_holder_reservation(async {
            platform
                .lock()
                .await
                .read_intent(
                    crate::native_admission_source::store::OperationKind::Deliver,
                    operation,
                )
                .await
        })
        .await
        .ok()?;
    let stack = intent.unit_kind == "ITEM" && intent.quantity.is_some_and(|quantity| quantity > 0);
    ((stack || intent.quantity == Some(1))
        && intent.account_id == uuid_text(binding.account_id.as_bytes())
        && intent.offer_key.as_deref() == Some(binding.offer_key.as_str())
        && intent.catalog_revision.as_deref() == Some(binding.catalog_revision.as_str()))
    .then_some(intent)
}

async fn publish(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    platform: &StorePlatform,
    operation_id: [u8; 16],
    intent: &crate::native_admission_source::store::DeliveryIntent,
    receipt: &crate::durability::store::DeliveryReceipt,
) -> Option<()> {
    // Publication is best effort here: the outbox keeps the receipt until Platform accepts it.
    let acknowledged = owner
        .root
        .without_holder_reservation(async {
            let mut client = platform.lock().await;
            if let Ok(bytes) =
                client.delivery_receipt(intent, &receipt.recovery_generation, &receipt.decided_at)
            {
                client.publish_receipt(&bytes).await.is_ok()
            } else {
                false
            }
        })
        .await;
    if acknowledged {
        let _ = owner
            .root
            .mark_store_receipt_acknowledged(operation_id)
            .await;
    }
    Some(())
}

fn flag_claim_checkout(error: &crate::durability::store::StoreDurabilityError) {
    if let crate::durability::store::StoreDurabilityError::Unavailable(error) = error {
        host::flag_checkout_ref(error);
    }
}

/// The current gameplay fence of an Active session whose item fence is still current.
async fn gameplay_fence(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
) -> Option<CurrentCharacterGameplayFence> {
    browse_fence(owner, admitted).await.ok()
}

/// The session that looks at the Store, as of one snapshot beside the write holder. It shows
/// offers and balances and buys nothing: a purchase proves its own fence.
async fn look_fence(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
) -> Result<CurrentCharacterGameplayFence, RefusalDetail> {
    let expected = admitted.item_fence.ok_or(RefusalDetail::AuthorityChanged)?;
    owner
        .root
        .observe_current_gameplay_fence(owner.character, admitted.game_session_id, false)
        .await
        .map_err(|error| match error {
            CharacterAuthorityError::Rejected => RefusalDetail::AuthorityChanged,
            CharacterAuthorityError::Unavailable(error) => {
                purchase_recovery::flag_durable(&error);
                RefusalDetail::Unavailable
            }
            _ => RefusalDetail::Unavailable,
        })?
        .filter(|fence| fence.item_fence() == expected)
        .ok_or(RefusalDetail::AuthorityChanged)
}

async fn browse_fence(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
) -> Result<CurrentCharacterGameplayFence, RefusalDetail> {
    let expected = admitted.item_fence.ok_or(RefusalDetail::AuthorityChanged)?;
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(probe) = STORE_REDISPATCH_PROBE.try_with(Arc::clone)
        && probe.armed.swap(false, std::sync::atomic::Ordering::SeqCst)
    {
        probe.retry_fence.notify_one();
        probe.continue_fence.notified().await;
    }
    let (current, _) = FreshAdmissionStore::from_root(owner.root.clone())
        .current_session_at(admitted.game_session_id)
        .await
        .inspect_err(purchase_recovery::flag_durable)
        .map_err(|_| RefusalDetail::Unavailable)?;
    if (current.session_state() != host::GameSessionState::Active
        && !(current.session_state() == host::GameSessionState::Reconnectable
            && purchase_recovery::recovering(admitted)))
        || host::item_fence_of(current) != Some(expected)
    {
        return Err(RefusalDetail::AuthorityChanged);
    }
    let revision = owner
        .root
        .read_current_character(owner.character, expected.character_id)
        .await
        .inspect_err(|error| {
            if let CharacterAuthorityError::Unavailable(error) = error {
                purchase_recovery::flag_durable(error);
            }
        })
        .map_err(|error| match error {
            CharacterAuthorityError::Rejected => RefusalDetail::AuthorityChanged,
            _ => RefusalDetail::Unavailable,
        })?
        .revision;
    Ok(CurrentCharacterGameplayFence {
        expected_character_revision: revision,
        character_id: expected.character_id,
        game_session_id: expected.game_session_id,
        connection_generation: expected.connection_generation,
        character_lease_generation: expected.character_lease_generation,
        runtime_scope: expected.runtime_scope,
        scope_ownership_generation: expected.scope_ownership_generation,
    })
}

/// The delivered item's UUIDv7 identity, fixed by its operation so every retry mints the same item.
fn item_instance_id(operation_id: &[u8; 16]) -> [u8; 16] {
    let mut digest = Sha256::new();
    digest.update(b"oteryn:store-delivery-item:v1\0");
    digest.update(operation_id);
    let mut id = [0; 16];
    id.copy_from_slice(&digest.finalize()[..16]);
    id[6] = 0x70 | (id[6] & 0x0f);
    id[8] = 0x80 | (id[8] & 0x3f);
    id
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn parse_history_cursor(text: &str) -> Option<(u64, [u8; 16])> {
    let (milliseconds, identifier) = text.split_once('.')?;
    if milliseconds.is_empty()
        || !milliseconds.bytes().all(|byte| byte.is_ascii_digit())
        || identifier.len() != 32
        || !identifier
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let milliseconds = u64::try_from(milliseconds.parse::<i64>().ok()?).ok()?;
    let mut id = [0; 16];
    for (index, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(identifier.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some((milliseconds, id))
}

fn format_history_cursor(purchased_at_ms: u64, purchase_request_id: &[u8; 16]) -> String {
    let identifier: String = purchase_request_id
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{purchased_at_ms}.{identifier}")
}

pub fn uuid_bytes(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || text.len() != 36 {
        return None;
    }
    let mut bytes = [0; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
#[path = "store/platform_price_list_tests.rs"]
mod platform_price_list_tests;

#[cfg(test)]
#[path = "store/services_amendment_tests.rs"]
mod services_amendment_tests;

#[cfg(test)]
#[path = "store/tests.rs"]
mod tests;

// Platform has one currency: Oteryn Coins. Every coin is transferable.
fn platform_currency(
    currency: rules::CurrencyKind,
) -> Result<&'static str, wire::StorePurchaseCode> {
    match currency {
        rules::CurrencyKind::TibiaCoin => Ok("COINS"),
        rules::CurrencyKind::TransferableTibiaCoin => {
            Err(wire::StorePurchaseCode::OfferUnavailable)
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct StoreLookupProbe {
    pub at_lookup: tokio::sync::Notify,
    pub continue_lookup: tokio::sync::Notify,
    pub actor_ended: tokio::sync::Notify,
    pub continue_teardown: tokio::sync::Notify,
}
#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STORE_LOOKUP_PROBE: Arc<StoreLookupProbe>;
}

#[cfg(any(test, feature = "test-support"))]
async fn probe_store_lookup() {
    if let Ok(probe) = STORE_LOOKUP_PROBE.try_with(Arc::clone) {
        probe.at_lookup.notify_one();
        probe.continue_lookup.notified().await;
    }
}

pub async fn execute_with_catalogue<'a>(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    find: impl FnOnce(&str) -> Option<&'a RuntimeCatalogue>,
) -> (CommandStatus, Vec<u8>) {
    let Ok((request, customization)) = wire::decode_purchase_request_with_hireling(payload) else {
        return REJECTED;
    };
    if let Some(offer) = rules::prey_offer(&request.offer_key)
                && !service_session::sold(&request.catalog_revision, &request.offer_key)
                // A v1 quote stays on the v1 path while this World has no Prey v2 sales.
                && (platform_unit(&request.catalog_revision, &request.offer_key).is_none()
                    || prey_v2::sells(owner, admitted).await)
    {
        if customization.is_some() {
            return REJECTED;
        }
        let Some(result) = prey_v2::purchase(owner, admitted, &request, offer).await else {
            return REJECTED;
        };
        return wire::encode_purchase_result(&result)
            .map_or(REJECTED, |bytes| (CommandStatus::Accepted, bytes));
    }
    let catalogue = find(&request.offer_key);
    if customization.is_none()
        && catalogue.is_none_or(|catalogue| {
            catalogue.rules.revision() != request.catalog_revision
                || catalogue.rules.offer(&request.offer_key).is_none()
        })
    {
        match services::resume_old_quote(owner, admitted, &request, command_id).await {
            Some(Some(result)) => return purchase_reply(admitted, &result),
            Some(None) => {}
            None => return REJECTED,
        }
    }
    let Some(catalogue) = catalogue else {
        return REJECTED;
    };
    let Some(result) = purchase(
        owner,
        admitted,
        catalogue,
        command_id,
        request,
        customization,
    )
    .await
    else {
        return REJECTED;
    };
    purchase_reply(admitted, &result)
}

fn purchase_reply(
    admitted: AdmittedSession,
    result: &wire::StorePurchaseResult,
) -> (CommandStatus, Vec<u8>) {
    let selected = |id| admitted.continuity.selected_capabilities.contains(id);
    if result.code == wire::StorePurchaseCode::OfferUnavailable
        && selected(wire::CAPABILITY_STORE_REFUSAL_REASON_V1)
        && let Some(reason) = purchase_recovery::refusal_reason()
    {
        return (
            CommandStatus::Accepted,
            wire::encode_refused_purchase(reason),
        );
    }
    wire::encode_purchase_result_selected(
        selected(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1),
        result,
    )
    .map_or(REJECTED, |bytes| (CommandStatus::Accepted, bytes))
}
