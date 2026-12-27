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
    if quest_shops::ordinary_requirement(npc).is_some() {
        return cache.contains(&(
            npc.into(),
            ordinary_offer_id(&offer.item.key),
            offer.direction,
        ));
    }
    match quest_shops::shops().and_then(|shops| {
        quest_shops::required(
            shops,
            npc,
            &offer.item,
            offer.direction,
            offer.unit_price,
            offer.count.unwrap_or(1),
        )
    }) {
        Ok(None) => true,
        Ok(Some(source)) => cache.contains(&(
            npc.into(),
            protected_offer_id(&source.item, source.unit_price, source.count.unwrap_or(1)),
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
}
