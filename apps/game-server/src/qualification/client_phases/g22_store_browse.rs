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
const PURCHASE: &str = "store:exercise-sword";
const TIBIA_COIN: &str = "TIBIA_COIN";

pub(super) struct Expected {
    revision: String,
    prices: BTreeMap<String, u64>,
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
    let quotes = catalogue(client, expected, balance).await?;
    let (_, products) = ranked(client, clients, expected, balance, false).await?;
    check_quotes(&quotes, &products, expected)?;
    for sort in 1..=4 {
        let (order, sorted) = featured(client, sort, balance).await?;
        if sorted != products || order != sorted_keys(&products, sort) {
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

async fn purchase(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: &Expected,
) -> TestResult {
    let request = store_wire::StorePurchaseRequest {
        purchase_request_id: crate::node::operator_files::uuid_v7()?,
        offer_key: PURCHASE.into(),
        catalog_revision: expected.revision.clone(),
        price: expected.prices[PURCHASE],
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
        .map_err(|error| format!("purchase status {status:?}, decode: {error:?}"))?;
    let (Some(order), Some(_operation)) = (reply.order_id, reply.operation_id) else {
        return Err(format!(
            "purchase did not return order and operation: {:?}",
            reply.code
        )
        .into());
    };
    if status != CommandStatus::Accepted || reply.code != store_wire::StorePurchaseCode::Accepted {
        return Err(format!("purchase refused: {status:?} {:?}", reply.code).into());
    }
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_store_purchase_history
         WHERE uuid_send(purchase_request_id)=$1 AND uuid_send(order_id)=$2
           AND account_id=$3::uuid AND offer_key=$4 AND catalog_revision=$5
           AND price=$6 AND currency=$7)",
    )
    .bind(request.purchase_request_id.as_slice())
    .bind(order.as_slice())
    .bind(&clients.accounts[1])
    .bind(PURCHASE)
    .bind(&request.catalog_revision)
    .bind(i64::try_from(request.price)?)
    .bind(TIBIA_COIN)
    .fetch_one(&mut connection)
    .await?;
    if !recorded {
        return Err("accepted Platform purchase has no matching Game history receipt".into());
    }
    evidence("G22_CHECK sandbox-purchase-and-receipt PASS");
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
                || product.offer.currency != TIBIA_COIN
                || product.revision != expected.revision
        })
    {
        return Err("featured Store differs from the expected Global offer set".into());
    }
    let mut order: Vec<_> = expected.prices.keys().cloned().collect();
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let counts: BTreeMap<String, i64> = sqlx::query_as(
        "SELECT offer_key, purchases FROM game_store_offer_popularity WHERE offer_key = ANY($1)",
    )
    .bind(&order)
    .fetch_all(&mut connection)
    .await?
    .into_iter()
    .collect();
    // The summary is sparse: only a recorded purchase creates a count.
    let expected_counts = if purchased {
        BTreeMap::from([(PURCHASE.to_owned(), 1)])
    } else {
        BTreeMap::new()
    };
    if counts != expected_counts {
        return Err(format!(
            "featured popularity counts differ: expected {expected_counts:?}, observed {counts:?}"
        )
        .into());
    }
    order.sort_by_key(|key| Reverse(expected_counts.contains_key(key)));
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
    let products = [("a", "Beta", 10), ("b", "alpha", 10), ("c", "Alpha", 20)]
        .into_iter()
        .map(|(key, title, price)| {
            (
                key.to_owned(),
                wire::Product {
                    category: EXERCISE_WEAPONS.into(),
                    revision: String::new(),
                    offer: store_wire::StoreOffer {
                        offer_key: key.into(),
                        title: title.into(),
                        price,
                        currency: String::new(),
                    },
                    artwork: wire::Artwork::default(),
                },
            )
        })
        .collect();
    assert_eq!(sorted_keys(&products, 1), ["b", "c", "a"]);
    assert_eq!(sorted_keys(&products, 2), ["a", "b", "c"]);
    assert_eq!(sorted_keys(&products, 3), ["a", "b", "c"]);
    assert_eq!(sorted_keys(&products, 4), ["c", "a", "b"]);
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

fn sorted_keys(products: &Products, sort: u8) -> Vec<String> {
    let mut ordered: Vec<_> = products.values().collect();
    match sort {
        1 => ordered.sort_by_key(|product| product.offer.title.to_lowercase()),
        2 => ordered.sort_by_key(|product| Reverse(product.offer.title.to_lowercase())),
        3 => ordered.sort_by_key(|product| product.offer.price),
        4 => ordered.sort_by_key(|product| Reverse(product.offer.price)),
        _ => {}
    }
    ordered
        .into_iter()
        .map(|product| product.offer.offer_key.clone())
        .collect()
}
