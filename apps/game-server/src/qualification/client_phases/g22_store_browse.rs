//! Read the pinned offers and Platform wallet through the running node, then relog.
use super::*;
use oteryn_dev_client::client_ui::{hireling_management, store as store_ui};
use oteryn_protocol_oteryn::store as store_wire;
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

const EXERCISE_WEAPONS: &str = "consumables.exercise-weapons";
const PLATFORM_CATALOGUE: &[u8] =
    include_bytes!("../../../../../rulesets/economy/store/platform-catalogue.json");

type Products = BTreeMap<String, wire::Product>;
pub(super) type Ranked = (Vec<String>, Products);

const ITEM_CATALOGUE: &[u8] =
    include_bytes!("../../../../../rulesets/economy/store/catalogue.json");
const COSMETICS: &[u8] = include_bytes!("../../../../../rulesets/economy/store/cosmetics.json");
const HIRELINGS: &[u8] = include_bytes!("../../../../../rulesets/economy/store/hirelings.json");
const BLESSINGS: &[u8] =
    include_bytes!("../../../../../rulesets/character/blessings/catalogue.json");
const COSMETIC_ART: &[u8] =
    include_bytes!("../../../../../content/cosmetics/outfits/authoring.json");
const PURCHASE_PLAN: &[u8] =
    include_bytes!("../../../../../tools/qualification/game_platform/g22-purchases.json");
pub(super) const PURCHASE: &str = "store:exercise-sword";
pub(super) const SWORD_PRICE: u64 = 25;
pub(super) const SWORD_CHARGES: u32 = 500;
const TIBIA_COIN: &str = "TIBIA_COIN";

pub(super) struct Expected {
    revision: String,
    prices: BTreeMap<String, u64>,
    titles: BTreeMap<String, String>,
    purchase_plan: Vec<(String, u64)>,
    exercise_looks: BTreeMap<String, u32>,
    artwork: BTreeMap<String, wire::Artwork>,
    offer_categories: BTreeMap<String, String>,
    categories: Vec<wire::Category>,
}

#[derive(serde::Deserialize)]
struct Catalogue<T> {
    offers: Vec<T>,
}

#[derive(serde::Deserialize)]
struct PlatformOffer {
    offer_key: String,
    unit_price: String,
    purchasable: bool,
}

#[derive(serde::Deserialize)]
struct GameOffer {
    key: String,
    title: String,
    category: String,
    #[serde(default = "enabled")]
    enabled: bool,
    item: Option<GameItem>,
    preview: Option<Preview>,
    hireling: Option<HirelingOffer>,
}

fn enabled() -> bool {
    true
}

#[derive(serde::Deserialize)]
struct GameItem {
    key: String,
}

#[derive(serde::Deserialize)]
struct Preview {
    kind: u8,
    key: String,
}

#[derive(serde::Deserialize)]
struct HirelingOffer {
    source_id: u16,
}

#[derive(serde::Deserialize)]
struct CosmeticAuthoring {
    document: CosmeticArtwork,
}

#[derive(serde::Deserialize)]
struct CosmeticArtwork {
    outfits: Vec<OutfitArtwork>,
    mounts: Vec<MountArtwork>,
}

#[derive(serde::Deserialize)]
struct OutfitArtwork {
    key: String,
    male: Look,
    female: Look,
}

#[derive(serde::Deserialize)]
struct MountArtwork {
    key: String,
    look: Look,
}

#[derive(serde::Deserialize)]
struct Look {
    id: u32,
}

fn authored_artwork(offer: &GameOffer, art: &CosmeticArtwork) -> TestResult<wire::Artwork> {
    let (kind, looks) = if let Some(preview) = &offer.preview {
        match preview.kind {
            2 => {
                let outfit = art
                    .outfits
                    .iter()
                    .find(|row| row.key == preview.key)
                    .ok_or("missing authored Store outfit artwork")?;
                (2, [outfit.male.id, outfit.female.id])
            }
            3 => {
                let mount = art
                    .mounts
                    .iter()
                    .find(|row| row.key == preview.key)
                    .ok_or("missing authored Store mount artwork")?;
                (3, [mount.look.id; 2])
            }
            _ => return Err("unexpected authored Store preview kind".into()),
        }
    } else if let Some(hireling) = &offer.hireling {
        let outfit = match hireling.source_id {
            25440 => 0,
            2001..=2009 => 1 << (hireling.source_id - 2001),
            1001..=1004 | 25437 | 25438 => return Ok(wire::Artwork::default()),
            _ => return Err("unexpected authored Hireling offer".into()),
        };
        // The client Hireling wardrobe owns the Crystal male/female look IDs.
        let look = |sex| {
            hireling_management::outfits(&hireling_management::wire::Entry {
                hireling: [0; 16],
                name: String::new(),
                sex,
                look_type: 0,
                colors: [0; 4],
                skills: 0,
                outfits: outfit,
                position: None,
            })
            .last()
            .map(|(_, id)| u32::from(*id))
            .ok_or("missing client Hireling wardrobe look")
        };
        (2, [look(1)?, look(2)?])
    } else if let Some(item) = &offer.item {
        let id = item
            .key
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("Store item has no authored Global item ID")?
            .parse()?;
        (1, [id; 2])
    } else {
        return Ok(wire::Artwork::default());
    };
    if looks.contains(&0) {
        return Err("authored Store artwork has a zero look ID".into());
    }
    Ok(wire::Artwork { kind, looks })
}

#[derive(serde::Deserialize)]
struct Blessings {
    blessings: Vec<Blessing>,
}

#[derive(serde::Deserialize)]
struct Blessing {
    storage_key: String,
    name: String,
}

impl Expected {
    pub(super) fn load() -> TestResult<Self> {
        let platform: Catalogue<PlatformOffer> = serde_json::from_slice(PLATFORM_CATALOGUE)?;
        let art: CosmeticAuthoring = serde_json::from_slice(COSMETIC_ART)?;
        let mut prices = BTreeMap::new();
        for offer in platform
            .offers
            .into_iter()
            .filter(|offer| offer.purchasable)
        {
            if prices
                .insert(offer.offer_key, offer.unit_price.parse()?)
                .is_some()
            {
                return Err("duplicate pinned Global Store offer".into());
            }
        }
        let mut titles = BTreeMap::new();
        let mut artwork = BTreeMap::new();
        let mut exercise_looks = BTreeMap::new();
        let mut offer_categories = BTreeMap::new();
        for document in [ITEM_CATALOGUE, COSMETICS, HIRELINGS] {
            let authored: Catalogue<GameOffer> = serde_json::from_slice(document)?;
            for offer in authored.offers.into_iter().filter(|offer| offer.enabled) {
                let expected_art = authored_artwork(&offer, &art.document)?;
                if offer.category == EXERCISE_WEAPONS {
                    if expected_art.kind != 1 || expected_art.looks[0] != expected_art.looks[1] {
                        return Err("exercise weapon has invalid authored artwork".into());
                    }
                    exercise_looks.insert(offer.key.clone(), expected_art.looks[0]);
                }
                artwork.insert(offer.key.clone(), expected_art);
                offer_categories.insert(offer.key.clone(), offer.category);
                if titles.insert(offer.key, offer.title).is_some() {
                    return Err("duplicate authored Global Store title".into());
                }
            }
        }
        for blessing in serde_json::from_slice::<Blessings>(BLESSINGS)?.blessings {
            let key = blessing
                .storage_key
                .strip_prefix("oteryn:blessing.")
                .ok_or("invalid authored blessing key")?;
            let key = format!("store:blessing:{key}");
            artwork.insert(key.clone(), wire::Artwork::default());
            offer_categories.insert(key.clone(), "consumables.blessings".into());
            if titles.insert(key, blessing.name).is_some() {
                return Err("duplicate authored Global blessing title".into());
            }
        }
        if !prices.keys().eq(titles.keys()) {
            return Err("authored Global titles and Platform offer keys differ".into());
        }
        let purchase_plan: Vec<(String, u64)> = serde_json::from_slice(PURCHASE_PLAN)?;
        let plan_counts: BTreeMap<_, _> = purchase_plan
            .iter()
            .map(|(key, count)| (key, count))
            .collect();
        if purchase_plan
            .first()
            .map(|(key, count)| (key.as_str(), *count))
            != Some((PURCHASE, 1))
            || plan_counts.len() != purchase_plan.len()
            || purchase_plan
                .iter()
                .skip(1)
                .map(|(_, count)| count)
                .collect::<BTreeSet<_>>()
                .len()
                < 3
            || purchase_plan
                .iter()
                .any(|(key, count)| *count == 0 || !exercise_looks.contains_key(key))
            || prices.get(PURCHASE) != Some(&SWORD_PRICE)
        {
            return Err("invalid G22 live popularity purchase plan".into());
        }
        let categories = authored_categories(offer_categories.values());
        Ok(Self {
            revision: Sha256::digest(PLATFORM_CATALOGUE)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            prices,
            titles,
            purchase_plan,
            exercise_looks,
            artwork,
            offer_categories,
            categories,
        })
    }

    pub(super) fn sword_item_id(&self) -> TestResult<u16> {
        Ok(u16::try_from(self.exercise_looks[PURCHASE])?)
    }

    pub(super) fn check_sword_quote(&self, quote: &store_wire::StorePurchaseRequest) -> TestResult {
        if quote.offer_key != PURCHASE
            || quote.catalog_revision != self.revision
            || quote.price != SWORD_PRICE
            || quote.currency != TIBIA_COIN
        {
            return Err(
                "native confirmation differs from the authored Exercise Sword quote".into(),
            );
        }
        Ok(())
    }

    pub(super) fn check_sword_search(&self, page: &wire::Page, balance: u64) -> TestResult {
        if !matches!(page.products.as_slice(), [sword]
            if sword.offer.offer_key == PURCHASE && self.matches_product(sword))
            || !page.next.is_empty()
            || !self.matches_page_metadata(page, balance)
        {
            return Err(
                "featured search did not render exactly the authored Exercise Sword".into(),
            );
        }
        Ok(())
    }

    fn matches_product(&self, product: &wire::Product) -> bool {
        let key = &product.offer.offer_key;
        self.artwork.get(key) == Some(&product.artwork)
            && self.offer_categories.get(key) == Some(&product.category)
            && self.prices.get(key) == Some(&product.offer.price)
            && self.titles.get(key) == Some(&product.offer.title)
            && product.offer.currency == TIBIA_COIN
            && product.revision == self.revision
    }

    fn matches_page_metadata(&self, page: &wire::Page, balance: u64) -> bool {
        page.categories == self.categories
            && page.total == balance
            && !page.transferable_known
            && page.transferable == 0
    }
}

fn authored_categories<'a>(
    offer_categories: impl Iterator<Item = &'a String>,
) -> Vec<wire::Category> {
    let mut paths = BTreeSet::from([
        "boosts",
        "consumables",
        "cosmetics",
        "extras",
        "premium-time",
    ]);
    for category in offer_categories {
        let mut path = category.as_str();
        loop {
            paths.insert(path);
            let Some((parent, _)) = path.rsplit_once('.') else {
                break;
            };
            path = parent;
        }
    }
    let mut categories = vec![wire::Category {
        key: "featured".into(),
        parent: String::new(),
        title: "Home".into(),
    }];
    categories.extend(paths.into_iter().map(|path| {
        let (parent, leaf) = path.rsplit_once('.').unwrap_or(("", path));
        let title = leaf
            .split('-')
            .map(|word| {
                let mut chars = word.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_uppercase().collect::<String>() + chars.as_str()
                })
            })
            .collect::<Vec<_>>()
            .join(" ");
        wire::Category {
            key: path.into(),
            parent: parent.into(),
            title,
        }
    }));
    categories
}

pub(super) struct PurchaseReceipt {
    order: [u8; 16],
    operation: [u8; 16],
    offer: String,
}

pub(super) async fn purchase_and_check(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: &Expected,
) -> TestResult<(store_wire::StoreCataloguePage, Ranked, Vec<PurchaseReceipt>)> {
    let balance = expected
        .purchase_plan
        .iter()
        .map(|(key, count)| expected.prices[key] * count)
        .sum();
    let mut panel = store_panel();
    let quotes = catalogue_into(client, &mut panel, expected, balance).await?;
    let (_, products) = ranked(client, clients, expected, balance, false, false).await?;
    check_quotes(&quotes, &products, expected)?;
    check_sorts(client, expected, balance, &products, false).await?;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let sword = purchase(
        client,
        &mut panel,
        &mut database,
        &clients.accounts[1],
        expected,
        PURCHASE,
    )
    .await?;
    check_sword_inbox(client, clients, expected, &sword, false).await?;
    let mut receipts = vec![sword];
    for (offer, count) in expected.purchase_plan.iter().skip(1) {
        for _ in 0..*count {
            receipts.push(purchase(client, &mut panel, &mut database, &clients.accounts[1], expected, offer).await?);
            verdict::Harness::global().progress("store-live-popularity-purchase");
        }
    }
    check_coin_history(client, expected, &receipts).await?;
    evidence("G22_CHECK live-popularity-purchases PASS axe=1 bow=2 club=3 sword=1");
    let after = catalogue(client, expected, 0).await?;
    let ranked = ranked(client, clients, expected, 0, true, false).await?;
    if ranked.1 != products || after.offers != quotes.offers {
        return Err("Store offer details changed after purchase".into());
    }
    check_quotes(&after, &ranked.1, expected)?;
    Ok((after, ranked, receipts))
}

pub(super) async fn check_sorts(
    client: &mut DevClientSession,
    expected: &Expected,
    balance: u64,
    products: &Products,
    fresh: bool,
) -> TestResult {
    for sort in 1..=4 {
        let (order, sorted) = featured(client, expected, sort, balance).await?;
        if &sorted != products || order != sorted_keys(&expected.titles, &expected.prices, sort) {
            return Err(format!("featured catalogue or order differs for sort {sort}").into());
        }
        verdict::Harness::global().progress("store-featured-sort");
    }
    evidence(&format!(
        "G22_CHECK featured-sorts PASS offers={} fresh={fresh}",
        products.len()
    ));
    Ok(())
}

async fn purchase(
    client: &mut DevClientSession,
    panel: &mut store_ui::StorePanel,
    database: &mut sqlx::PgConnection,
    account: &str,
    expected: &Expected,
    offer: &str,
) -> TestResult<PurchaseReceipt> {
    let price = expected.prices[offer];
    let index = panel.catalogue.as_ref().and_then(|page| page.offers.iter().position(|row| row.offer_key == offer))
        .ok_or("live Store catalogue does not show the offer")?;
    let command = store_ui::confirm_purchase(panel, index, true).ok_or("native purchase confirmation missing")?;
    let request = store_wire::decode_purchase_request(&command.payload)
        .map_err(|error| format!("purchase confirmation: {error:?}"))?;
    if command.command_type != store_wire::COMMAND_TYPE_STORE_PURCHASE || request.offer_key != offer
        || request.price != price || request.currency != TIBIA_COIN || request.catalog_revision != expected.revision
    {
        return Err("native confirmation differs from the authored quote".into());
    }
    let response = super::send_reply(client, command.capability, command.command_type, &command.payload).await?;
    let status = response.status;
    store_ui::apply_result(panel, &response);
    let reply = store_wire::decode_purchase_result(&response.payload)
        .map_err(|error| format!("purchase {offer} status {status:?}, decode: {error:?}"))?;
    let (Some(order), Some(operation)) = (reply.order_id, reply.operation_id) else {
        return Err(format!(
            "purchase {offer} missing order or operation: {:?}",
            reply.code
        )
        .into());
    };
    if status != CommandStatus::Accepted || reply.code != store_wire::StorePurchaseCode::Accepted {
        return Err(format!("purchase {offer} refused: {status:?} {:?}", reply.code).into());
    }

    let time: i64 = sqlx::query_scalar(
        "SELECT h.purchased_at_ms FROM game_store_purchase_history h
         WHERE uuid_send(h.purchase_request_id)=$1 AND uuid_send(h.order_id)=$2
           AND h.account_id=$3::text::uuid AND h.offer_key=$4 AND h.catalog_revision=$5
           AND h.price=$6 AND h.currency=$7",
    )
    .bind(request.purchase_request_id.as_slice())
    .bind(order.as_slice())
    .bind(account)
    .bind(offer)
    .bind(&expected.revision)
    .bind(i64::try_from(price)?)
    .bind(TIBIA_COIN)
    .fetch_optional(database)
    .await?
    .ok_or_else(|| format!("accepted Platform purchase {offer} has no matching Game history"))?;
    if time <= 0 {
        return Err("accepted Store purchase has no positive time".into());
    }
    evidence(&format!(
        "G22_CHECK live-purchase-history PASS offer={offer}"
    ));
    Ok(PurchaseReceipt { order, operation, offer: offer.into() })
}

pub(super) async fn check_sword_inbox(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: &Expected,
    sword: &PurchaseReceipt,
    fresh: bool,
) -> TestResult {
    let entries = read_inbox(client).await?;
    let item_id = expected.sword_item_id()?;
    // Bind the client entry to its exact durable item without claiming it.
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let (instance, key, revision, fulfilment, quantity): (sqlx::types::Uuid, String, String, String, i64) = sqlx::query_as(
        "SELECT i.item_instance_id, d.definition_production_key, d.definition_revision_ref, r.fulfilment_unit_id, d.quantity
         FROM store_delivery_receipts r
         JOIN game_item_character_inbox_locations i USING (item_instance_id, world_id, character_id)
         JOIN game_item_instances d USING (item_instance_id, world_id)
         WHERE uuid_send(r.operation_id)=$1 AND r.account_id=$2::text::uuid
           AND uuid_send(r.character_id)=$3 AND d.lifecycle=1",
    )
    .bind(sword.operation.as_slice())
    .bind(&clients.accounts[1])
    .bind(clients.characters[1].as_slice())
    .fetch_optional(&mut connection)
    .await?
    .ok_or("accepted Exercise Sword has no matching Game delivery receipt and Inbox location")?;
    let swords: Vec<_> = entries
        .iter()
        .filter(|entry| entry.item_id == item_id)
        .collect();
    if quantity != 1 || !matches!(swords.as_slice(), [entry] if entry.claim_key() == fulfilment) {
        return Err("buyer Store Inbox must contain exactly one sword matching the receipt".into());
    }
    let source = check_sword_charges(&mut connection, instance, &key, &revision, item_id).await?;
    if !fresh {
        evidence("G22_CHECK sandbox-purchase-and-receipt PASS offer=store:exercise-sword");
    }
    evidence(&format!(
        "G22_CHECK purchased-sword-inbox PASS quantity={quantity} charges={SWORD_CHARGES} charge_source={source} fresh={fresh}"
    ));
    Ok(())
}

pub(super) async fn check_sword_charges(
    connection: &mut sqlx::PgConnection,
    instance: sqlx::types::Uuid,
    key: &str,
    revision: &str,
    item_id: u16,
) -> TestResult<&'static str> {
    if key != format!("oteryn:item.tibia.i{item_id}") {
        return Err("Store Inbox sword does not match its delivered definition".into());
    }
    let state =
        crate::durability::item_timed_state::load_timed_state(connection, instance.as_bytes())
            .await
            .map_err(|error| format!("Store Inbox sword timed state: {error:?}"))?;
    // Exercise training treats an absent timed row as revision zero with the
    // native definition's full charges. An existing row remains authoritative.
    let (charges, source) = match state {
        Some(state) => (
            state.values.and_then(|value| value.charges()),
            "timed-state",
        ),
        None => (
            Some(native_full_charges(key, revision)?),
            "definition-default",
        ),
    };
    if charges != Some(SWORD_CHARGES) {
        return Err(
            format!("Store Inbox sword has {charges:?} charges, expected {SWORD_CHARGES}").into(),
        );
    }
    Ok(source)
}

fn native_full_charges(key: &str, revision: &str) -> TestResult<u32> {
    use crate::content::ReferenceItemField::Known;
    use crate::content::native_gameplay::ItemProfilesDocument;
    let profiles: ItemProfilesDocument = serde_json::from_slice(include_bytes!(
        "../../../../../content/items/definitions/spell-native-profiles.json"
    ))?;
    let item = profiles
        .records
        .iter()
        .find(|row| {
            row.production_definition.family == "Item"
                && row.production_definition.production_key == key
                && row.production_definition.revision_ref == revision
        })
        .ok_or("delivered Sword's exact native definition is absent")?;
    let Known(charges) = &item.semantics.charges else {
        return Err("delivered Sword's native definition lacks charges".into());
    };
    let Known(count) = charges.count else {
        return Err("delivered Sword's native definition lacks a charge count".into());
    };
    Ok(count)
}

pub(super) async fn read_inbox(
    client: &mut DevClientSession,
) -> TestResult<Vec<store_wire::StoreInboxEntry>> {
    read_inbox_into(client, &mut store_panel()).await
}

pub(super) async fn read_inbox_into(
    client: &mut DevClientSession,
    panel: &mut store_ui::StorePanel,
) -> TestResult<Vec<store_wire::StoreInboxEntry>> {
    let query = store_ui::inbox_query(None).ok_or("native Store Inbox query missing")?;
    let command = store_ui::request(panel, query).ok_or("native Store Inbox action missing")?;
    let reply = super::send_reply(
        client,
        command.capability,
        command.command_type,
        &command.payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Store Inbox refused: {:?}", reply.status).into());
    }
    store_ui::apply_result(panel, &reply);
    if let Some(feedback) = &panel.feedback {
        return Err(feedback.to_owned().into());
    }
    let page = &panel.inbox;
    if page.next.is_some() || page.lamp_definition.is_some() || page.claims_require_channel {
        return Err("expected a complete channel Store Inbox page".into());
    }
    Ok(page.entries.clone())
}

pub(super) async fn coin_history(
    client: &mut DevClientSession,
) -> TestResult<store_wire::CoinHistoryPage> {
    let mut panel = store_ui::StorePanel {
        open: true,
        selected: true,
        ..Default::default()
    };
    let command = store_ui::coin_history(&mut panel, false)
        .ok_or("Store History screen did not issue a command")?;
    if command.command_type != store_wire::COMMAND_TYPE_STORE_HISTORY_PAGE {
        return Err("Store History screen issued the wrong command".into());
    }
    let reply = super::send_reply(
        client,
        command.capability,
        command.command_type,
        &command.payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Store History screen refused: {:?}", reply.status).into());
    }
    store_ui::apply_result(&mut panel, &reply);
    if panel.page != store_ui::StorePage::CoinHistory {
        return Err("Store History screen did not open its ledger".into());
    }
    let page = panel
        .coin_history
        .page
        .ok_or("Store History screen did not load its ledger")?;
    Ok(page)
}

pub(super) fn is_sword_debit(entry: &store_wire::CoinHistoryEntry, order: [u8; 16]) -> bool {
    entry.order_id == Some(order)
        && entry.kind == "STORE_PURCHASE"
        && entry.offer_key.as_deref() == Some(PURCHASE)
        && entry.currency == "COINS"
        && entry.available_delta == -(SWORD_PRICE as i64)
        && entry.reserved_delta == 0
        && entry.quantity == Some(1)
        && entry.created_at > 0
}

pub(super) async fn check_coin_history(
    client: &mut DevClientSession,
    expected: &Expected,
    purchases: &[PurchaseReceipt],
) -> TestResult {
    let page = coin_history(client).await?;
    let mut orders: BTreeMap<_, _> = purchases.iter().map(|receipt| (receipt.order, receipt.offer.as_str())).collect();
    let mut amounts = BTreeMap::<&str, Vec<i64>>::new();
    if orders.len() != purchases.len() || !page.next_page_cursor.is_empty() {
        return Err("Store History must contain one complete page of distinct purchase orders".into());
    }
    for debit in page.entries.iter().filter(|entry| entry.kind == "STORE_PURCHASE") {
        let offer = debit.order_id.and_then(|order| orders.remove(&order)).ok_or("Store History contains an unexpected or repeated debit")?;
        let amount = -i64::try_from(expected.prices[offer])?;
        if debit.offer_key.as_deref() != Some(offer) || debit.currency != "COINS"
            || debit.available_delta != amount || debit.reserved_delta != 0
            || debit.quantity != Some(1) || debit.created_at == 0
        {
            return Err(format!("Store History has an incorrect debit for {offer}").into());
        }
        amounts.entry(offer).or_default().push(amount);
    }
    if !orders.is_empty()
        || amounts.len() != expected.purchase_plan.len()
        || expected.purchase_plan.iter().any(|(offer, count)| {
            amounts.get(offer.as_str()).is_none_or(|rows| rows.len() as u64 != *count)
        })
    {
        return Err("Store History is missing expected purchase debits".into());
    }
    evidence(&format!("G22_CHECK player-coin-history PASS command=184 debits={} amounts={}", purchases.len(), serde_json::to_string(&amounts)?));
    Ok(())
}

pub(super) async fn ranked(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: &Expected,
    balance: u64,
    purchased: bool,
    extra_sword: bool,
) -> TestResult<Ranked> {
    let (popular, products) = featured(client, expected, 0, balance).await?;
    if products.len() != expected.prices.len()
        || products.iter().any(|(key, product)| {
            expected.prices.get(key) != Some(&product.offer.price)
                || expected.titles.get(key) != Some(&product.offer.title)
                || product.offer.currency != TIBIA_COIN
                || product.revision != expected.revision
        })
    {
        return Err("featured Store differs from the expected Global offer set".into());
    }
    let mut order: Vec<_> = expected.prices.keys().cloned().collect();
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let counts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT offer_key, purchases FROM game_store_offer_popularity WHERE offer_key = ANY($1)",
    )
    .bind(&order)
    .fetch_all(&mut connection)
    .await?;
    let counts: BTreeMap<_, _> = counts
        .into_iter()
        .map(|(key, count)| Ok((key, u64::try_from(count)?)))
        .collect::<Result<_, std::num::TryFromIntError>>()?;
    // The summary is sparse. Every live purchase must contribute a stored count.
    let mut expected_counts: BTreeMap<_, _> = if purchased {
        expected.purchase_plan.iter().cloned().collect()
    } else {
        BTreeMap::new()
    };
    if extra_sword {
        *expected_counts.entry(PURCHASE.to_owned()).or_insert(0) += 1;
    }
    if counts != expected_counts {
        return Err(format!(
            "featured popularity counts differ: expected {expected_counts:?}, observed {counts:?}"
        )
        .into());
    }
    order.sort_by_key(|key| Reverse(expected_counts.get(key).copied().unwrap_or(0)));
    if popular != order {
        return Err("featured popularity order differs from the expected receipt counts".into());
    }
    evidence(&format!(
        "G22_CHECK featured-popularity PASS offers={} purchased={purchased}",
        products.len()
    ));
    Ok((popular, products))
}

#[cfg(test)]
#[test]
fn g22_featured_sort_uses_offer_key_to_break_ties() {
    let titles = BTreeMap::from([
        ("a".into(), "Beta".into()),
        ("b".into(), "alpha".into()),
        ("c".into(), "Alpha".into()),
    ]);
    let prices = BTreeMap::from([("a".into(), 10), ("b".into(), 10), ("c".into(), 20)]);
    assert_eq!(sorted_keys(&titles, &prices, 1), ["b", "c", "a"]);
    assert_eq!(sorted_keys(&titles, &prices, 2), ["a", "b", "c"]);
    assert_eq!(sorted_keys(&titles, &prices, 3), ["a", "b", "c"]);
    assert_eq!(sorted_keys(&titles, &prices, 4), ["c", "a", "b"]);
}

async fn featured(
    client: &mut DevClientSession,
    expected: &Expected,
    sort: u8,
    balance: u64,
) -> TestResult<Ranked> {
    let mut panel = store_panel();
    let mut order = Vec::new();
    let mut products = BTreeMap::new();
    for index in 0..8 {
        let command = store_ui::browse(&mut panel, "featured", "", sort, i8::from(index != 0))
            .ok_or("native featured page action missing")?;
        let reply = super::send_reply(client, command.capability, command.command_type, &command.payload).await?;
        store_ui::apply_result(&mut panel, &reply);
        if let Some(feedback) = &panel.feedback {
            return Err(feedback.to_owned().into());
        }
        let page = panel.browser.page.clone().ok_or("native Store did not render featured page")?;
        let remaining = expected
            .prices
            .len()
            .checked_sub(order.len())
            .ok_or("extra featured products")?;
        if remaining == 0
            || page.products.len() != remaining.min(32)
            || page.next.is_empty() != (remaining <= 32)
            || !expected.matches_page_metadata(&page, balance)
        {
            return Err(format!(
                "invalid featured metadata or page boundary for sort {sort} after {} offers",
                order.len()
            )
            .into());
        }
        for product in page.products {
            let key = product.offer.offer_key.clone();
            if !expected.matches_product(&product) {
                return Err(
                    format!("featured Store metadata differs for {key} on sort {sort}").into(),
                );
            }
            order.push(key.clone());
            if products.insert(key, product).is_some() {
                return Err(format!("duplicate Store offer for sort {sort}").into());
            }
        }
        if page.next.is_empty() {
            return Ok((order, products));
        }
    }
    Err(format!("featured Store pagination exceeded its bound for sort {sort}").into())
}

pub(super) async fn catalogue(
    client: &mut DevClientSession,
    expected: &Expected,
    balance: u64,
) -> TestResult<store_wire::StoreCataloguePage> {
    catalogue_into(client, &mut store_panel(), expected, balance).await
}

pub(super) fn store_panel() -> store_ui::StorePanel {
    store_ui::StorePanel { open: true, selected: true, ..Default::default() }
}

async fn catalogue_into(
    client: &mut DevClientSession,
    panel: &mut store_ui::StorePanel,
    expected: &Expected,
    balance: u64,
) -> TestResult<store_wire::StoreCataloguePage> {
    let command = store_ui::select_category(panel, EXERCISE_WEAPONS).ok_or("native catalogue action missing")?;
    let reply = super::send_reply(client, command.capability, command.command_type, &command.payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Store catalogue quote status {:?}", reply.status).into());
    }
    store_ui::apply_result(panel, &reply);
    let page = panel.catalogue.clone().ok_or("native Store did not render its catalogue")?;
    if page.catalog_revision != expected.revision
        || (page.total_coins, page.transferable_coins) != (balance, balance)
        || !page.next_page_cursor.is_empty()
        || page.offers.len() != expected.exercise_looks.len()
    {
        return Err("exercise-weapons page differs from pinned catalogue or sandbox wallet".into());
    }
    let keys: BTreeSet<_> = page
        .offers
        .iter()
        .map(|offer| offer.offer_key.as_str())
        .collect();
    if keys.len() != page.offers.len()
        || page.offers.iter().any(|offer| {
            !expected.exercise_looks.contains_key(&offer.offer_key)
                || expected.prices.get(&offer.offer_key) != Some(&offer.price)
                || expected.titles.get(&offer.offer_key) != Some(&offer.title)
                || offer.currency != TIBIA_COIN
        })
    {
        return Err("exercise-weapons quotes differ from the expected Global offer set".into());
    }
    evidence(&format!(
        "G22_CHECK catalogue-balance PASS offers={} available={balance}",
        page.offers.len()
    ));
    Ok(page)
}

pub(super) fn check_quotes(
    page: &store_wire::StoreCataloguePage,
    products: &Products,
    expected: &Expected,
) -> TestResult {
    let keys: BTreeSet<_> = page
        .offers
        .iter()
        .map(|offer| offer.offer_key.as_str())
        .collect();
    let featured_keys: BTreeSet<_> = products
        .values()
        .filter(|product| product.category == EXERCISE_WEAPONS)
        .map(|product| product.offer.offer_key.as_str())
        .collect();
    if keys.len() != page.offers.len() || keys != featured_keys {
        return Err("exercise-weapons offer keys differ between catalogue and browse".into());
    }
    for offer in &page.offers {
        let product = &products[&offer.offer_key];
        if &product.offer != offer
            || product.revision != page.catalog_revision
            || product.artwork.kind != 1
            || product.artwork.looks != [expected.exercise_looks[&offer.offer_key]; 2]
        {
            return Err("exercise-weapons browse projection differs from its pinned quote".into());
        }
    }
    Ok(())
}

fn sorted_keys(
    titles: &BTreeMap<String, String>,
    prices: &BTreeMap<String, u64>,
    sort: u8,
) -> Vec<String> {
    let mut ordered: Vec<_> = titles.keys().cloned().collect();
    match sort {
        1 => ordered.sort_by_key(|key| titles[key].to_lowercase()),
        2 => ordered.sort_by_key(|key| Reverse(titles[key].to_lowercase())),
        3 => ordered.sort_by_key(|key| prices[key]),
        4 => ordered.sort_by_key(|key| Reverse(prices[key])),
        _ => {}
    }
    ordered
}
