//! Display snapshots are advisory; the ordinary trade writer rechecks every source predicate.
use super::*;
use crate::content::npc_catalogue::quest_shops;
use crate::content::{
    ProjectV2DefinitionRef, ProjectV2ServiceOffer, ProjectV2ServiceOfferDirection,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use std::collections::BTreeSet;

type Visible = BTreeSet<(String, String, ProjectV2ServiceOfferDirection)>;

fn ordinary_offer_id(item_key: &str) -> String {
    format!("ordinary:{item_key}")
}

// The other tuple slots hold the NPC and direction. Length-prefix the item key
// so the boundary between key and revision is unambiguous.
pub(super) fn protected_offer_id(
    item: &ProjectV2DefinitionRef,
    unit_price: u64,
    count: u32,
) -> String {
    format!(
        "protected:{:?}:{unit_price}:{count}:{}:{}{}",
        item.family,
        item.key.len(),
        item.key,
        item.revision
    )
}

/// Preserve the blank scroll's additional completion and backpack requirement in the quote.
pub(super) async fn blank_scroll_available(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: super::super::connection::UseCommand,
    intent: &NpcTalkIntent,
) -> bool {
    let (Some(fence), Ok(text)) = (command.item_fence, ChatText::parse(&intent.text)) else {
        return false;
    };
    let key = quest_shops::ALBINIUS;
    if !asks_to_trade_for(key, text.as_str()) {
        return false;
    }
    let session = command.game_session_id;
    let chat = &admission.states.chat;
    {
        let runtime = admission.runtime.lock().await;
        let Some(npc) =
            service_context::npc_in_talk_range(&runtime, actor, session, intent.npc_actor)
                .filter(|npc| npc.key == key)
        else {
            return false;
        };
        let Some(entry) = chat.npc_talk().and_then(|book| book.get(key)) else {
            return false;
        };
        // A greeting can open focus and request the quote in the same intent.
        if chat.engaged(session) == Some(npc.actor) {
            if entry.dialogue_keyword_preempts_trade(key, text.as_str()) {
                return false;
            }
        } else if !entry.matches_greeting(text.as_str()) {
            return false;
        }
    }
    let completed = admission
        .states
        .quest_sessions
        .lock()
        .is_ok_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|entry| entry.copy.as_ref())
                .and_then(|copy| copy.states().get(quest_shops::FORGOTTEN_KNOWLEDGE))
                .is_some_and(|state| state.completed)
        });
    completed
        && admission
            .root
            .observe_character_backpack(admission.character, fence.character_id)
            .await
            .is_ok_and(|backpack| {
                backpack.is_some_and(|backpack| {
                    backpack
                        .entries
                        .iter()
                        .filter(|entry| {
                            entry.item.definition.family == "Item"
                                && entry.item.definition.production_key
                                    == quest_shops::HEAVY_OLD_TOME
                        })
                        .map(|entry| u64::from(entry.item.quantity))
                        .sum::<u64>()
                        >= 5
                })
            })
}

pub(super) fn eligible_items(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    native: Option<&crate::content::native_gameplay::NativeGameplayState>,
    blank_scroll_available: bool,
) -> Visible {
    let Ok(sessions) = admission.states.quest_sessions.lock() else {
        return Visible::new();
    };
    let Some(copy) = sessions.get(&session).and_then(|s| s.copy.as_ref()) else {
        return Visible::new();
    };
    let mut visible = Visible::new();
    if let Some(book) = admission.states.chat.npc_talk() {
        for (npc, _, track) in quest_shops::ORDINARY_REQUIREMENTS {
            if copy.tracks().get(track) != Some(&quest_shops::ORDINARY_UNLOCK_VALUE) {
                continue;
            }
            if let Some(entry) = book.get(npc) {
                for offer in entry.offers() {
                    if npc != quest_shops::ALBINIUS
                        || offer.item.key != quest_shops::BLANK_IMBUEMENT_SCROLL
                        || blank_scroll_available
                    {
                        visible.insert((
                            npc.into(),
                            ordinary_offer_id(&offer.item.key),
                            offer.direction,
                        ));
                    }
                }
            }
        }
    }
    let (Some(native), Ok(shops)) = (native, quest_shops::shops()) else {
        return visible;
    };
    for shop in shops {
        for offer in &shop.offers {
            if !quest_shops::eligible(offer, |r| copy.tracks().get(&r.track).copied()) {
                continue;
            }
            let item = crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: offer.item.key.clone(),
                revision_ref: offer.item.revision.clone(),
            };
            if super::super::item_ref_admission::generation_item_facts(native, &item).is_ok_and(
                |facts| {
                    facts.weight.is_some()
                        && !matches!(
                            facts.stack,
                            crate::durability::item_transfer::ItemStackClass::Unknown
                        )
                },
            ) {
                visible.insert((
                    shop.npc.clone(),
                    protected_offer_id(&offer.item, offer.unit_price, offer.count.unwrap_or(1)),
                    offer.direction,
                ));
            }
        }
    }
    visible
}

pub(super) fn visible(npc: &str, offer: &ProjectV2ServiceOffer, cache: &Visible) -> bool {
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
    pub(super) fn refresh_quest_shop_context(&self, session: GameSessionId, visible: Visible) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.entry(session).or_default().quest_shop_offers = visible;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quest_shop_projection_requires_exact_protected_offer_identity() -> Result<(), &'static str> {
        let shop = quest_shops::shops()?
            .iter()
            .find(|shop| shop.npc == "oteryn:npc.tarun")
            .ok_or("Tarun quest shop")?;
        let source = shop.offers.first().ok_or("Tarun source offer")?;
        let offer = ProjectV2ServiceOffer {
            item: source.item.clone(),
            direction: source.direction,
            unit_price: source.unit_price,
            currency: None,
            count: source.count,
            sub_type: source.sub_type,
            parity_pending: false,
        };
        let cache = |item, price, count| {
            [(
                shop.npc.clone(),
                protected_offer_id(item, price, count),
                offer.direction,
            )]
            .into()
        };
        let count = offer.count.unwrap_or(1);
        let mut other_revision = offer.item.clone();
        other_revision.revision.push_str("-other");

        assert!(visible(
            &shop.npc,
            &offer,
            &cache(&offer.item, offer.unit_price, count)
        ));
        assert!(
            !visible(
                &shop.npc,
                &offer,
                &cache(&offer.item, offer.unit_price + 1, count)
            ),
            "price aliases"
        );
        assert!(
            !visible(
                &shop.npc,
                &offer,
                &cache(&offer.item, offer.unit_price, count + 1)
            ),
            "count aliases"
        );
        assert!(
            !visible(
                &shop.npc,
                &offer,
                &cache(&other_revision, offer.unit_price, count)
            ),
            "revision aliases"
        );
        let mut other_family = offer.item.clone();
        other_family.family = crate::content::ProjectV2Family::Creature;
        assert!(
            !visible(
                &shop.npc,
                &offer,
                &cache(&other_family, offer.unit_price, count)
            ),
            "family aliases"
        );
        Ok(())
    }

    #[test]
    fn quest_shop_projection_keeps_ordinary_unlocks_separate() {
        let npc = quest_shops::ALBINIUS;
        let offer = ProjectV2ServiceOffer {
            item: ProjectV2DefinitionRef {
                family: crate::content::ProjectV2Family::Item,
                key: quest_shops::BLANK_IMBUEMENT_SCROLL.into(),
                revision: "definition-r1".into(),
            },
            direction: ProjectV2ServiceOfferDirection::SellToPlayer,
            unit_price: 1,
            currency: None,
            count: None,
            sub_type: None,
            parity_pending: false,
        };
        let cache = |id| [(npc.into(), id, offer.direction)].into();
        assert!(visible(
            npc,
            &offer,
            &cache(ordinary_offer_id(&offer.item.key))
        ));
        assert!(!visible(
            npc,
            &offer,
            &cache(protected_offer_id(&offer.item, offer.unit_price, 1))
        ));
    }
}
