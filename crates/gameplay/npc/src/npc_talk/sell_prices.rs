use super::{NpcServiceModel, NpcTalkBook};
use crate::content::ProjectV2ServiceOfferDirection::SellToPlayer;
use std::collections::HashMap;

pub(super) fn lowest_sell_prices(model: &NpcServiceModel) -> HashMap<(String, String), u64> {
    let mut prices = HashMap::<_, u64>::new();
    for offer in model
        .services()
        .values()
        .flat_map(|service| &service.offers)
    {
        if offer.direction == SellToPlayer {
            let price = offer.unit_price / u64::from(offer.count.unwrap_or(1));
            if price > 0 {
                prices
                    .entry((offer.item.key.clone(), offer.item.revision.clone()))
                    .and_modify(|lowest| *lowest = (*lowest).min(price))
                    .or_insert(price);
            }
        }
    }
    prices
}

impl NpcTalkBook {
    /// Lowest admitted gold sale quote per unit, independent of the player's shop access.
    pub fn lowest_sell_price(&self, key: &str, revision: &str) -> Option<u64> {
        self.lowest_sell_prices
            .get(&(key.to_owned(), revision.to_owned()))
            .copied()
    }
}
