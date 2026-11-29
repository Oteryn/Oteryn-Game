//! Read the pinned offers and Platform wallet through the running node, then relog.
use super::*;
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
const PURCHASE_SEEDS: [(&str, u64); 3] = [
    ("store:exercise-axe", 1),
    ("store:exercise-bow", 2),
    ("store:exercise-club", 3),
];
const PURCHASE: &str = "store:exercise-sword";
const TIBIA_COIN: &str = "TIBIA_COIN";

pub(super) struct Expected {
    revision: String,
    prices: BTreeMap<String, u64>,
    titles: BTreeMap<String, String>,
    seed_counts: BTreeMap<String, u64>,
    exercise_looks: BTreeMap<String, u32>,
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
}

fn enabled() -> bool {
    true
}

#[derive(serde::Deserialize)]
struct GameItem {
    key: String,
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
        let game: Catalogue<GameOffer> = serde_json::from_slice(ITEM_CATALOGUE)?;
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
        for document in [ITEM_CATALOGUE, COSMETICS, HIRELINGS] {
            let authored: Catalogue<GameOffer> = serde_json::from_slice(document)?;
            for offer in authored.offers.into_iter().filter(|offer| offer.enabled) {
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
            if titles
                .insert(format!("store:blessing:{key}"), blessing.name)
                .is_some()
            {
                return Err("duplicate authored Global blessing title".into());
            }
        }
        if !prices.keys().eq(titles.keys()) {
            return Err("authored Global titles and Platform offer keys differ".into());
        }
        let seed_counts: BTreeMap<String, u64> = PURCHASE_SEEDS
            .into_iter()
            .map(|(key, count)| (key.to_owned(), count))
            .collect();
        let distinct_counts: BTreeSet<_> = seed_counts.values().collect();
        if distinct_counts.len() < 3
            || seed_counts.contains_key(PURCHASE)
            || seed_counts
                .iter()
                .any(|(key, count)| *count == 0 || !prices.contains_key(key))
        {
            return Err("invalid G22 popularity seed plan".into());
        }
        let mut exercise_looks = BTreeMap::new();
        for offer in game
            .offers
            .into_iter()
            .filter(|offer| offer.enabled && offer.category == EXERCISE_WEAPONS)
        {
            // These pinned Crystal-derived item keys encode the Global public item id.
            let item = offer.item.ok_or("exercise weapon has no authored item")?;
            let look = item
                .key
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("exercise weapon has no Global item id")?
                .parse()?;
            if look == 0
                || !prices.contains_key(&offer.key)
                || exercise_looks.insert(offer.key, look).is_some()
            {
                return Err("invalid pinned Global exercise weapon".into());
            }
        }
        if !exercise_looks.contains_key(PURCHASE) {
            return Err("pinned purchase fixture missing".into());
        }
        Ok(Self {
            revision: Sha256::digest(PLATFORM_CATALOGUE)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            prices,
            titles,
            seed_counts,
            exercise_looks,
        })
    }
}

pub(super) async fn purchase_and_check(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: &Expected,
) -> TestResult<(store_wire::StoreCataloguePage, Ranked)> {
    let balance = expected.prices[PURCHASE];
    seed_purchase_history(clients, expected).await?;
    let quotes = catalogue(client, expected, balance).await?;
    let (_, products) = ranked(client, clients, expected, balance, false).await?;
    check_quotes(&quotes, &products, expected)?;
    for sort in 1..=4 {
        let (order, sorted) = featured(client, sort, balance).await?;
        if sorted != products || order != sorted_keys(&expected.titles, &expected.prices, sort) {
            return Err(format!("featured catalogue or order differs for sort {sort}").into());
        }
        verdict::Harness::global().progress("store-featured-sort");
    }
    evidence(&format!(
        "G22_CHECK featured-sorts PASS offers={}",
        products.len()
    ));
    purchase(client, clients, expected).await?;
    let after = catalogue(client, expected, 0).await?;
    let ranked = ranked(client, clients, expected, 0, true).await?;
    if ranked.1 != products || after.offers != quotes.offers {
        return Err("Store offer details changed after purchase".into());
    }
    check_quotes(&after, &ranked.1, expected)?;
    Ok((after, ranked))
}

async fn seed_purchase_history(clients: &SeamClients<'_>, expected: &Expected) -> TestResult {
    // Imported history uses the other fixture account and the real popularity trigger.
    // These rows have no pending delivery operations or wallet effects.
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = connection.begin().await?;
    for (key, count) in &expected.seed_counts {
        let seeded = sqlx::query(
            "WITH fixture AS MATERIALIZED (
                SELECT game_character_uuid_v7() AS purchase_id,
                       game_character_uuid_v7() AS order_id, c.account_id, c.character_id
                FROM game_character_roots c CROSS JOIN generate_series(1::bigint, $1)
                WHERE c.account_id=$2::text::uuid AND uuid_send(c.character_id)=$3
                  AND uuid_send(c.world_id)=$4
             ), journal AS (
                INSERT INTO store_purchase_requests
                    (purchase_request_id, account_id, character_id, binding_digest, state, answer)
                SELECT purchase_id, account_id, character_id, decode(repeat('00', 32), 'hex'), 2,
                       convert_to(jsonb_build_object('result', 'ACCEPTED', 'order_id', order_id,
                                                     'operation_ids', '[]'::jsonb)::text, 'UTF8')
                FROM fixture RETURNING purchase_request_id
             )
             INSERT INTO game_store_purchase_history
                (purchase_request_id, account_id, character_id, order_id, offer_key,
                 catalog_revision, price, currency, purchased_at_ms)
             SELECT purchase_id, account_id, character_id, order_id, $5, $6, $7, $8,
                    (extract(epoch FROM statement_timestamp()) * 1000)::bigint
             FROM fixture JOIN journal ON journal.purchase_request_id=fixture.purchase_id",
        )
        .bind(i64::try_from(*count)?)
        .bind(&clients.accounts[0])
        .bind(clients.characters[0].as_slice())
        .bind(clients.world.as_slice())
        .bind(key)
        .bind(&expected.revision)
        .bind(i64::try_from(expected.prices[key])?)
        .bind(TIBIA_COIN)
        .execute(&mut *tx)
        .await?;
        if seeded.rows_affected() != *count {
            return Err(format!("wrong number of imported purchase rows for {key}").into());
        }
    }
    tx.commit().await?;
    evidence("G22_CHECK historical-popularity-purchase-seeds PASS");
    Ok(())
}

async fn purchase(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: &Expected,
) -> TestResult {
    let price = expected.prices[PURCHASE];
    let request = store_wire::StorePurchaseRequest {
        purchase_request_id: crate::node::operator_files::uuid_v7()?,
        offer_key: PURCHASE.into(),
        catalog_revision: expected.revision.clone(),
        price,
        currency: TIBIA_COIN.into(),
    };
    let payload = store_wire::encode_purchase_request(&request)
        .map_err(|error| format!("purchase encode: {error:?}"))?;
    let (status, payload) = super::send(
        client,
        store_wire::CAPABILITY_STORE_V1,
        store_wire::COMMAND_TYPE_STORE_PURCHASE,
        &payload,
    )
    .await?;
    let reply = store_wire::decode_purchase_result(&payload)
        .map_err(|error| format!("purchase {PURCHASE} status {status:?}, decode: {error:?}"))?;
    let (Some(order), Some(operation)) = (reply.order_id, reply.operation_id) else {
        return Err(format!(
            "purchase {PURCHASE} missing order or operation: {:?}",
            reply.code
        )
        .into());
    };
    if status != CommandStatus::Accepted || reply.code != store_wire::StorePurchaseCode::Accepted {
        return Err(format!("purchase {PURCHASE} refused: {status:?} {:?}", reply.code).into());
    }

    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let (time, fulfilment): (i64, String) = sqlx::query_as(
        "SELECT h.purchased_at_ms, r.fulfilment_unit_id FROM game_store_purchase_history h
         JOIN store_delivery_receipts r ON r.account_id=h.account_id AND r.character_id=h.character_id
         WHERE uuid_send(h.purchase_request_id)=$1 AND uuid_send(h.order_id)=$2
           AND h.account_id=$3::text::uuid AND h.offer_key=$4 AND h.catalog_revision=$5
           AND h.price=$6 AND h.currency=$7 AND uuid_send(r.operation_id)=$8",
    )
    .bind(request.purchase_request_id.as_slice())
    .bind(order.as_slice())
    .bind(&clients.accounts[1])
    .bind(PURCHASE)
    .bind(&expected.revision)
    .bind(i64::try_from(price)?)
    .bind(TIBIA_COIN)
    .bind(operation.as_slice())
    .fetch_optional(&mut connection)
    .await?
    .ok_or("accepted Platform purchase has no matching Game history and delivery receipt")?;
    if time <= 0 {
        return Err("accepted Store purchase has no positive time".into());
    }
    evidence("G22_CHECK sandbox-purchase-and-receipt PASS");

    let (status, payload) = super::send(
        client,
        store_wire::CAPABILITY_STORE_V1,
        store_wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
        store_wire::STORE_INBOX_QUERY,
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!("Store Inbox refused: {status:?}").into());
    }
    let entries = store_wire::decode_inbox_entries(&payload)
        .map_err(|error| format!("Store Inbox decode: {error:?}"))?;
    let sword = u16::try_from(expected.exercise_looks[PURCHASE])?;
    if !entries
        .iter()
        .any(|entry| entry.item_id == sword && entry.claim_key() == fulfilment)
    {
        return Err("purchased sword missing from the buyer's Store Inbox".into());
    }
    evidence("G22_CHECK purchased-sword-inbox PASS");

    let request = store_wire::encode_history_request(&store_wire::StoreHistoryRequest {
        page_cursor: String::new(),
    })
    .map_err(|error| format!("Store history request: {error:?}"))?;
    let (status, payload) = super::send(
        client,
        store_wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1,
        store_wire::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE,
        &request,
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!("Store purchase history refused: {status:?}").into());
    }
    let history = store_wire::decode_history_page(&payload)
        .map_err(|error| format!("Store history decode: {error:?}"))?;
    let time = u64::try_from(time)?;
    if !history.entries.iter().any(|entry| {
        entry.order_id == order
            && entry.offer_key == PURCHASE
            && entry.price == price
            && entry.purchased_at_unix_ms == time
            && entry.catalog_revision == expected.revision
            && entry.currency == TIBIA_COIN
    }) {
        return Err("Store history is missing the exact purchase offer, price, or time".into());
    }
    evidence("G22_CHECK player-purchase-history PASS");
    Ok(())
}

pub(super) async fn ranked(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: &Expected,
    balance: u64,
    purchased: bool,
) -> TestResult<Ranked> {
    let (popular, products) = featured(client, 0, balance).await?;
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
    // The summary is sparse: every seeded or newly purchased offer must have
    // an explicit count. The remaining authored offers have zero purchases.
    let mut expected_counts = expected.seed_counts.clone();
    if purchased {
        expected_counts.insert(PURCHASE.to_owned(), 1);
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

async fn featured(client: &mut DevClientSession, sort: u8, balance: u64) -> TestResult<Ranked> {
    let mut cursor = String::new();
    let mut order = Vec::new();
    let mut products = BTreeMap::new();
    for _ in 0..8 {
        let page = super::browse(client, sort, &cursor).await?;
        if page.products.is_empty()
            || !page
                .categories
                .iter()
                .any(|category| category.key == EXERCISE_WEAPONS)
            || page.total != balance
            || page.transferable_known
        {
            return Err(format!("invalid featured Store page for sort {sort}").into());
        }
        for product in page.products {
            let key = product.offer.offer_key.clone();
            order.push(key.clone());
            if products.insert(key, product).is_some() {
                return Err(format!("duplicate Store offer for sort {sort}").into());
            }
        }
        if page.next.is_empty() {
            return Ok((order, products));
        }
        cursor = page.next;
    }
    Err(format!("featured Store pagination exceeded its bound for sort {sort}").into())
}

pub(super) async fn catalogue(
    client: &mut DevClientSession,
    expected: &Expected,
    balance: u64,
) -> TestResult<store_wire::StoreCataloguePage> {
    let request = store_wire::encode_catalogue_request(&store_wire::StoreCatalogueRequest {
        category: EXERCISE_WEAPONS.into(),
        page_cursor: String::new(),
    })
    .map_err(|error| format!("catalogue request: {error:?}"))?;
    let (status, payload) = super::send(
        client,
        store_wire::CAPABILITY_STORE_V1,
        store_wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
        &request,
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!("Store catalogue quote status {status:?}").into());
    }
    let page = store_wire::decode_catalogue_page(&payload)
        .map_err(|error| format!("catalogue response: {error:?}"))?;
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
