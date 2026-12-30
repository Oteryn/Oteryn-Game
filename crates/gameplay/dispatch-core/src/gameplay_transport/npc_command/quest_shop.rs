//! Core part of `gameplay_transport::npc_command::quest_shop`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::content::ProjectV2DefinitionRef;
use crate::content::ProjectV2ServiceOffer;
use crate::content::ProjectV2ServiceOfferDirection;
use crate::content::npc_catalogue::quest_shops;
use std::collections::BTreeSet;

pub type Visible = BTreeSet<(String, String, ProjectV2ServiceOfferDirection)>;

pub fn ordinary_offer_id(item_key: &str) -> String {
    format!("ordinary:{item_key}")
}

// The other tuple slots hold the NPC and direction. Length-prefix the item key
// so the boundary between key and revision is unambiguous.
pub fn protected_offer_id(item: &ProjectV2DefinitionRef, unit_price: u64, count: u32) -> String {
    format!(
        "protected:{:?}:{unit_price}:{count}:{}:{}{}",
        item.family,
        item.key.len(),
        item.key,
        item.revision
    )
}

pub fn visible(npc: &str, offer: &ProjectV2ServiceOffer, cache: &Visible) -> bool {
    if offer.direction == ProjectV2ServiceOfferDirection::BuyFromPlayer {
        let Ok(rule) = quest_shops::sales::matching(npc, &offer.item.key) else {
            return false;
        };
        if let Some(sale) = rule
            && !cache.contains(&(npc.into(), sale.requirement.track.clone(), offer.direction))
        {
            return false;
        }
    }
    if quest_shops::ordinary_requirement(npc).is_some() {
        return cache.contains(&(
            npc.into(),
            ordinary_offer_id(&offer.item.key),
            offer.direction,
        ));
    }
    quest_shops::shops().is_ok_and(|shops| visible_in(shops, npc, offer, cache))
}

/// Of an offer with several prices only the one that the character pays is in `cache`.
pub fn visible_in(
    shops: &[quest_shops::Shop],
    npc: &str,
    offer: &ProjectV2ServiceOffer,
    cache: &Visible,
) -> bool {
    let count = offer.count.unwrap_or(1);
    match quest_shops::required(
        shops,
        npc,
        &offer.item,
        offer.direction,
        offer.unit_price,
        count,
    ) {
        Ok(None) => true,
        Ok(Some(source)) => cache.contains(&(
            npc.into(),
            protected_offer_id(&source.item, offer.unit_price, count),
            source.direction,
        )),
        Err(_) => false,
    }
}

impl NpcConversations {
    pub fn refresh_quest_shop_context(&self, session: GameSessionId, visible: Visible) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.entry(session).or_default().quest_shop_offers = visible;
        }
    }

    /// The open window belongs to an NPC whose prices follow a quest, so the trade refreshes
    /// the context first.
    pub fn shows_conditional_prices(&self, session: GameSessionId) -> bool {
        self.sessions.lock().is_ok_and(|sessions| {
            sessions.get(&session).is_some_and(|state| {
                state.window.is_some() && quest_shops::has_conditional_prices(&state.window_npc_key)
            })
        })
    }

    /// A quest state moved the shown offer to another price, or away.
    pub(super) fn quest_price_moved(
        &self,
        session: GameSessionId,
        npc: &str,
        offer: &ProjectV2ServiceOffer,
    ) -> bool {
        quest_shops::has_conditional_prices(npc)
            && self.sessions.lock().is_ok_and(|sessions| {
                sessions
                    .get(&session)
                    .is_none_or(|state| !visible(npc, offer, &state.quest_shop_offers))
            })
    }
}
