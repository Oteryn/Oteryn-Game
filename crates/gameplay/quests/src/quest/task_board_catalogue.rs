//! Task Board catalogue keyed by the authored Tibia item identities.
//! Prices: data/scripts/lib/task_board_shop.lua:33-248.
//! Delivery ranges: https://tibia.fandom.com/wiki/Delivery_Task (archive 2026-09-04).
//! The portable grappling hook 35588 is the approved replacement for 5800 (PR #2764).
//! Item 821 retains its authored fixed amount pending a Global range.
use std::{
    collections::BTreeSet,
    ops::{Deref, RangeInclusive},
    sync::LazyLock,
};

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum TaskBoardShopKind {
    Item,
    Mount,
    Outfit,
    ItemDouble,
    Promotion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskBoardShopOffer {
    pub id: u16,
    pub kind: TaskBoardShopKind,
    pub name: &'static str,
    pub appearance_or_item: u16,
    pub addon: u8,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub second_item: Option<u16>,
    pub points: u32,
}

impl TaskBoardShopOffer {
    /// Crystal weekly shop cpp:595-610,638-650 also wraps non-pickupable rewards.
    /// That includes Cerberus 31465: appearance take=false, even without wrapableTo.
    /// PR #2764 ANSWERs 6542950356/6544295916 leave the Item/House slice separate: the writer
    /// must refuse these offers without debiting points or reserving an Inbox slot.
    #[must_use]
    pub const fn requires_decoration_kit(&self) -> bool {
        matches!(self.id, 10..=22)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeeklyDeliveryItem {
    pub item_id: u16,
    #[serde(deserialize_with = "quantity_range")]
    pub quantity: RangeInclusive<u32>,
}

fn quantity_range<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<RangeInclusive<u32>, D::Error> {
    let [min, max] = <[u32; 2]>::deserialize(input)?;
    if min == 0 || min > max {
        return Err(serde::de::Error::custom("invalid delivery quantity range"));
    }
    Ok(min..=max)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "'de: 'static"))]
struct Catalogue {
    shop_offers: Vec<TaskBoardShopOffer>,
    retired_delivery_items: Vec<u16>,
    delivery_items: Vec<WeeklyDeliveryItem>,
}

fn parse(input: &'static str) -> Result<Catalogue, String> {
    let catalogue: Catalogue = serde_json::from_str(input).map_err(|error| error.to_string())?;
    if catalogue.shop_offers.is_empty() || catalogue.delivery_items.is_empty() {
        return Err("empty Task Board catalogue".into());
    }
    for (index, offer) in catalogue.shop_offers.iter().enumerate() {
        if usize::from(offer.id) != index {
            return Err(format!("expected shop offer {index}, found {}", offer.id));
        }
    }
    let mut seen = BTreeSet::new();
    for id in catalogue
        .delivery_items
        .iter()
        .map(|item| item.item_id)
        .chain(catalogue.retired_delivery_items.iter().copied())
    {
        if id == 0 || !seen.insert(id) {
            return Err(format!("invalid or duplicate delivery item {id}"));
        }
    }
    Ok(catalogue)
}

const SOURCE: &str = include_str!("../../../../../content/quests/task-board-catalogue.json");
static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    // The infallible slice interface must never publish a partial embedded catalogue.
    #[allow(clippy::expect_used)]
    parse(SOURCE).expect("invalid embedded Task Board catalogue")
});

/// Preserve both slice access and direct `for row in TABLE` iteration for existing callers.
pub struct CatalogueRows<T: 'static>(fn() -> &'static [T]);

impl<T> Deref for CatalogueRows<T> {
    type Target = [T];

    fn deref(&self) -> &Self::Target {
        (self.0)()
    }
}

impl<T> IntoIterator for CatalogueRows<T> {
    type Item = &'static T;
    type IntoIter = std::slice::Iter<'static, T>;

    fn into_iter(self) -> Self::IntoIter {
        (self.0)().iter()
    }
}

pub const SHOP_OFFERS: CatalogueRows<TaskBoardShopOffer> = CatalogueRows(|| &CATALOGUE.shop_offers);
/// Items retired from the weekly pool that saved assignments may still name.
pub const RETIRED_DELIVERY_ITEMS: CatalogueRows<u16> =
    CatalogueRows(|| &CATALOGUE.retired_delivery_items);
pub const DELIVERY_ITEMS: CatalogueRows<WeeklyDeliveryItem> =
    CatalogueRows(|| &CATALOGUE.delivery_items);

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn catalogue_matches_pre_move_rows_in_order() {
        let mut digest = Sha256::new();
        for offer in SHOP_OFFERS {
            digest.update(format!("{offer:?}\n"));
        }
        for id in RETIRED_DELIVERY_ITEMS {
            digest.update(format!("{id}\n"));
        }
        for item in DELIVERY_ITEMS {
            digest.update(format!("{}:{:?}\n", item.item_id, item.quantity));
        }
        // Captured from task_board_catalogue.rs at 55bc1012, before extraction.
        assert_eq!(
            (
                SHOP_OFFERS.len(),
                RETIRED_DELIVERY_ITEMS.len(),
                DELIVERY_ITEMS.len()
            ),
            (24, 1, 489)
        );
        assert_eq!(
            digest.finalize().as_slice(),
            &[
                97, 65, 242, 226, 173, 20, 9, 30, 240, 235, 84, 193, 246, 181, 213, 19, 61, 212,
                10, 221, 232, 246, 137, 254, 66, 113, 82, 84, 185, 90, 29, 227
            ]
        );
    }

    #[test]
    fn rejects_duplicate_ids_and_invalid_catalogue_fields() -> Result<(), serde_json::Error> {
        let data: serde_json::Value = serde_json::from_str(SOURCE)?;
        for (path, value) in [
            ("/shop_offers/1/id", data["shop_offers"][0]["id"].clone()),
            (
                "/delivery_items/1/item_id",
                data["delivery_items"][0]["item_id"].clone(),
            ),
            (
                "/retired_delivery_items/0",
                data["delivery_items"][0]["item_id"].clone(),
            ),
            ("/delivery_items/0/quantity", serde_json::json!([2, 1])),
            ("/delivery_items/0/quantity", serde_json::json!([0, 1])),
        ] {
            let mut changed = data.clone();
            if let Some(field) = changed.pointer_mut(path) {
                *field = value;
            }
            assert!(parse(changed.to_string().leak()).is_err(), "{path}");
        }
        assert!(parse(SOURCE.replacen('{', r#"{"unexpected":true,"#, 1).leak()).is_err());
        Ok(())
    }
}
