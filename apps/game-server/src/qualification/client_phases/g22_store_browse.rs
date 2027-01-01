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

pub(super) async fn check(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    quotes: &store_wire::StoreCataloguePage,
) -> TestResult<(Vec<String>, Products)> {
    let (popular, products) = featured(client, 0).await?;
    check_quotes(quotes, &products)?;
    let keys: Vec<_> = products.keys().cloned().collect();
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let ranks: BTreeMap<String, i64> = sqlx::query_as(
        "SELECT offer_key, purchases FROM game_store_offer_popularity WHERE offer_key = ANY($1)",
    )
    .bind(&keys)
    .fetch_all(&mut connection)
    .await?
    .into_iter()
    .collect();
    let mut expected = keys;
    expected.sort_by_key(|key| Reverse(ranks.get(key).copied().unwrap_or_default()));
    if popular != expected {
        return Err("featured popularity order differs from PostgreSQL".into());
    }
    evidence(&format!(
        "G22_CHECK featured-popularity PASS offers={}",
        products.len()
    ));
    for sort in 1..=4 {
        let (order, sorted) = featured(client, sort).await?;
        if sorted != products || order != sorted_keys(&products, sort) {
            return Err(format!("featured catalogue or order differs for sort {sort}").into());
        }
        verdict::Harness::global().progress("store-featured-sort");
    }
    evidence(&format!(
        "G22_CHECK featured-sorts PASS offers={}",
        products.len()
    ));
    Ok((popular, products))
}

pub(super) async fn reread(
    client: &mut DevClientSession,
    before: (Vec<String>, Products),
    quotes: &store_wire::StoreCataloguePage,
) -> TestResult {
    let restored = featured(client, 0).await?;
    if restored != before {
        return Err("featured popularity order or catalogue changed after relog".into());
    }
    check_quotes(quotes, &restored.1)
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
                    details: None,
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

async fn featured(client: &mut DevClientSession, sort: u8) -> TestResult<(Vec<String>, Products)> {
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
            || page.total != 0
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
    let revision: String = Sha256::digest(PLATFORM_CATALOGUE)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let pinned: serde_json::Value = serde_json::from_slice(PLATFORM_CATALOGUE)?;
    let quotes: BTreeMap<_, _> = pinned["offers"]
        .as_array()
        .ok_or("pinned Platform catalogue has no offers")?
        .iter()
        .filter_map(|quote| {
            Some((
                quote["offer_key"].as_str()?,
                quote["unit_price"].as_str()?.parse::<u64>().ok()?,
            ))
        })
        .collect();
    if page.catalog_revision != revision
        || (page.total_coins, page.transferable_coins) != (0, 0)
        || page.offers.is_empty()
        || !page.next_page_cursor.is_empty()
    {
        return Err(
            "exercise-weapons page differs from pinned catalogue or new-account wallet".into(),
        );
    }
    for offer in &page.offers {
        if quotes.get(offer.offer_key.as_str()) != Some(&offer.price) {
            return Err("exercise-weapons price differs from the pinned Platform quote".into());
        }
    }
    evidence(&format!(
        "G22_CHECK catalogue-balance PASS offers={} available=0",
        page.offers.len()
    ));
    Ok(page)
}

fn check_quotes(page: &store_wire::StoreCataloguePage, products: &Products) -> TestResult {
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
            || product.artwork.looks.contains(&0)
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
