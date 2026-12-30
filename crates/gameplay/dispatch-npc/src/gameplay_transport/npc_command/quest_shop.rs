//! Display snapshots are advisory; the ordinary trade writer rechecks every source predicate.
use super::host::{NpcHost, NpcOwner};
use super::*;
use crate::content::npc_catalogue::quest_shops;
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::{
    ProjectV2DefinitionRef, ProjectV2ServiceOffer, ProjectV2ServiceOfferDirection,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::quest_shop::protected_offer_id;
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::quest_shop::{
    Visible, ordinary_offer_id,
};

/// Preserve the blank scroll's additional completion and backpack requirement in the quote.
pub(super) async fn blank_scroll_available<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: super::host::UseCommand,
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
    let chat = admission.host.chat();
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
        .host
        .quest_sessions()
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

/// A quest can move the price while the window is open. Only the context of such a shop is
/// refreshed: the blank scroll of another shop depends on the words that opened its window.
pub(in crate::gameplay_transport) fn refresh_conditional_prices<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    native: &crate::content::native_gameplay::NativeGameplayState,
) {
    let conversations = admission.host.npc_conversations();
    if conversations.shows_conditional_prices(session) {
        conversations.refresh_quest_shop_context(
            session,
            eligible_items(admission, session, Some(native), false),
        );
    }
}

pub(super) fn eligible_items<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    native: Option<&crate::content::native_gameplay::NativeGameplayState>,
    blank_scroll_available: bool,
) -> Visible {
    let Ok(sessions) = admission.host.quest_sessions().lock() else {
        return Visible::new();
    };
    let Some(copy) = sessions.get(&session).and_then(|s| s.copy.as_ref()) else {
        return Visible::new();
    };
    let mut visible = Visible::new();
    if let Some(book) = admission.host.chat().npc_talk() {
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
            let Some(unit_price) =
                quest_shops::price(offer, |r| copy.tracks().get(&r.track).copied())
            else {
                continue;
            };
            let item = crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: offer.item.key.clone(),
                revision_ref: offer.item.revision.clone(),
            };
            if super::host::generation_item_facts(native, &item).is_ok_and(|facts| {
                facts.weight.is_some()
                    && !matches!(
                        facts.stack,
                        crate::durability::item_transfer::ItemStackClass::Unknown
                    )
            }) {
                visible.insert((
                    shop.npc.clone(),
                    protected_offer_id(&offer.item, unit_price, offer.count.unwrap_or(1)),
                    offer.direction,
                ));
            }
        }
    }
    visible
}

pub(super) fn service_open<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    npc: &str,
    text: &str,
) -> bool {
    use quest_shops::settlement::{Service, gate};
    let rule = match gate(npc) {
        Ok(Some(rule)) => rule,
        Ok(None) => return true,
        Err(_) => return false,
    };
    if rule.service == Service::Trade && !asks_to_trade_for(npc, text) {
        return true;
    }
    admission
        .host
        .quest_sessions()
        .lock()
        .ok()
        .is_some_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|s| s.copy.as_ref())
                .and_then(|copy| copy.tracks().get(rule.track))
                .is_some_and(|&value| value >= rule.minimum)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::quest_shop::{
        visible, visible_in,
    };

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
    fn a_quest_state_replaces_the_shown_price_before_the_purchase() -> Result<(), &'static str> {
        let requirement = quest_shops::Requirement {
            quest: "oteryn:quest.the_postman_missions_quest".into(),
            track: "oteryn:quest-progress/quest/u7_24/the_postman_missions/rank".into(),
            initial: 0,
            minimum: 5,
            maximum: 5,
        };
        let npc = "oteryn:npc.fixture_postman";
        let source = quest_shops::Offer {
            item: ProjectV2DefinitionRef {
                family: crate::content::ProjectV2Family::Item,
                key: "oteryn:item.tibia.i3503".into(),
                revision: "definition-r1".into(),
            },
            direction: ProjectV2ServiceOfferDirection::SellToPlayer,
            unit_price: 15,
            count: None,
            sub_type: None,
            requirements: Vec::new(),
            prices: vec![quest_shops::ConditionalPrice {
                unit_price: 10,
                requirements: vec![requirement],
            }],
        };
        let shops = [quest_shops::Shop {
            npc: npc.into(),
            service: "oteryn:service.quest_shop.fixture_postman".into(),
            offers: vec![source.clone()],
            sources: vec!["fixture".into()],
        }];
        let at_price = |unit_price| ProjectV2ServiceOffer {
            item: source.item.clone(),
            direction: source.direction,
            unit_price,
            currency: None,
            count: None,
            sub_type: None,
            parity_pending: false,
        };
        for (rank, shown, hidden) in [(4, 15, 10), (5, 10, 15)] {
            let price = quest_shops::price(&source, |_| Some(rank)).ok_or("price")?;
            assert_eq!(price, shown);
            let cache: Visible = [(
                npc.to_owned(),
                protected_offer_id(&source.item, price, 1),
                source.direction,
            )]
            .into();
            assert!(visible_in(&shops, npc, &at_price(shown), &cache));
            assert!(
                !visible_in(&shops, npc, &at_price(hidden), &cache),
                "the price of the other state at rank {rank}"
            );
        }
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
