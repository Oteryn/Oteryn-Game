//! One bounded offer catalogue for both fact selection and dialogue routing.
use super::*;

use std::borrow::Cow;
use std::sync::OnceLock;

#[cfg(test)]
#[path = "r4a3_offer_entries.rs"]
mod r4a3_offer_entries;

// Bound the shared catalogue and preserve its existing fixture allowance.
const MAX_OFFERS: usize = 750;
// Each Phase B key may publish a shard. Bound their combined rows separately
// from the existing sources, which already use nearly all of MAX_OFFERS.
const MAX_ENTRY_OFFERS: usize = oteryn_gameplay_quests::quest::authored_bindings::MAX_BOUND_QUESTS;
const SHARED_OFFERS: &str =
    include_str!("../../../../../../../content/quests/shared-reward-offers.json");
const SOURCES: &[&str] = &[
    // The free-account price takes precedence over the shared Hunter addon offer.
    include_str!("../../../../../../../content/quests/npc-offers/hunter-glove-sales.json"),
    SHARED_OFFERS,
    include_str!("../../../../../../../content/quests/chosen-reward-offers.json"),
    include_str!("../../../../../../../content/quests/npc-offers/an-interest-in-botany.json"),
    include_str!("../../../../../../../content/quests/npc-offers/ape-city.json"),
    include_str!("../../../../../../../content/quests/npc-offers/classic-quests.json"),
    include_str!("../../../../../../../content/quests/npc-offers/explorer-society.json"),
    include_str!("../../../../../../../content/quests/npc-offers/frosty-sleighs.json"),
    include_str!("../../../../../../../content/quests/npc-offers/l6-stories.json"),
    include_str!("../../../../../../../content/quests/npc-offers/m09-rookie.json"),
    include_str!("../../../../../../../content/quests/npc-offers/m16-targuna-marker.json"),
    include_str!("../../../../../../../content/quests/npc-offers/make-believe.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qc-programmes.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qc-twenty-miles.json"),
    include_str!("../../../../../../../content/quests/npc-offers/nomads-land.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qd-steal-from-thieves.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qnpcfx-koshei.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qnpcfx-m10.json"),
    include_str!("../../../../../../../content/quests/npc-offers/rookgaard-exchanges.json"),
    include_str!("../../../../../../../content/quests/npc-offers/stampor.json"),
    include_str!("../../../../../../../content/quests/npc-offers/threatened-dreams.json"),
    include_str!("../../../../../../../content/quests/npc-offers/classic-missions.json"),
    include_str!("../../../../../../../content/quests/npc-offers/newhaven-gustavo.json"),
    include_str!("../../../../../../../content/quests/npc-offers/quest-contacts.json"),
    include_str!("../../../../../../../content/quests/npc-offers/tibia-tales.json"),
    include_str!("../../../../../../../content/quests/npc-offers/too-hot-to-handle.json"),
    include_str!("../../../../../../../content/quests/npc-offers/top-of-the-city.json"),
    include_str!("../../../../../../../content/quests/npc-offers/tower-defence.json"),
    include_str!("../../../../../../../content/quests/npc-offers/travora-tickets.json"),
    include_str!("../../../../../../../content/quests/npc-offers/vampire-hunter.json"),
    include_str!("../../../../../../../content/quests/npc-offers/wrath-city.json"),
];

pub(super) fn load(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
) -> Option<Cow<'static, [Offer]>> {
    let offers = embedded()?;
    #[cfg(not(test))]
    let _ = admission;
    #[cfg(test)]
    if let Some(rows) = admission.states.npc_conversations.fixture_offer_rows.get() {
        let mut combined = offers.offers.clone();
        combined.extend(rows.iter().cloned());
        let capacity = if crate::r4_entries::R4_NPC_OFFERS.is_empty() {
            MAX_OFFERS
        } else {
            MAX_OFFERS + MAX_ENTRY_OFFERS
        };
        return valid(&combined, capacity).then_some(Cow::Owned(combined));
    }
    Some(Cow::Borrowed(&offers.offers))
}

pub(super) fn embedded() -> Option<&'static Offers> {
    static OFFERS: OnceLock<Option<Offers>> = OnceLock::new();
    OFFERS
        .get_or_init(|| parse(SOURCES, crate::r4_entries::R4_NPC_OFFERS))
        .as_ref()
}

fn parse(sources: &[&str], entries: &[(&str, &str)]) -> Option<Offers> {
    let mut offers = Offers {
        schema: 1,
        offers: Vec::new(),
    };
    for source in sources {
        offers.offers.extend(parse_document(source)?.offers);
    }
    offers
        .offers
        .extend(super::offer_match::rafzan_offers()?.offers);
    if !valid(&offers.offers, MAX_OFFERS) {
        return None;
    }
    let entry_start = offers.offers.len();
    for &(_, source) in entries {
        for offer in parse_document(source)?.offers {
            if offers.offers.len() - entry_start >= MAX_ENTRY_OFFERS
                || offers
                    .offers
                    .iter()
                    .any(|existing| same_offer_event(existing, &offer))
            {
                return None;
            }
            offers.offers.push(offer);
        }
    }
    valid(&offers.offers[entry_start..], MAX_ENTRY_OFFERS).then_some(offers)
}

fn parse_document(source: &str) -> Option<Offers> {
    let document: Offers = serde_json::from_str(source).ok()?;
    (document.schema == 1).then_some(document)
}

fn same_offer_event(left: &Offer, right: &Offer) -> bool {
    let same_speaker = left.matches_npc(&right.npc)
        || right.matches_npc(&left.npc)
        || right
            .shared_with
            .as_deref()
            .is_some_and(|npc| left.matches_npc(npc));
    let same_topic = if left.any_topic {
        right.any_topic || left.matches_topic(right.topic)
    } else {
        left.matches_topic(left.topic) && right.matches_topic(left.topic)
    };
    same_speaker
        && same_topic
        && (matches_phrase(left) && matches_phrase(right)
            || left
                .keywords
                .iter()
                .chain(&right.keywords)
                .any(|word| left.matches_keyword(word) && right.matches_keyword(word)))
}

fn matches_phrase(offer: &Offer) -> bool {
    offer.keywords.iter().any(|word| {
        offer.msg_contains
            || offer.crystal_keyword
            || matches!(
                (offer.npc.as_str(), word.as_str()),
                ("oteryn:npc.skjaar", _)
                    | (
                        "oteryn:npc.gnomargery",
                        "deliver" | "delivery" | "temperature" | "report"
                    )
                    | ("oteryn:npc.gnomilly", "track" | "tracking" | "report")
                    | ("oteryn:npc.jorge", "souvenir")
            )
    })
}

fn valid(offers: &[Offer], capacity: usize) -> bool {
    offers.len() <= capacity
        && !offers.iter().any(|offer| {
            // Only the two Explorer Society leaders share these source offers.
            offer.shared_with.as_deref().is_some_and(|other| {
                offer.npc != "oteryn:npc.angus" || other != "oteryn:npc.mortimer"
            }) || !offer.valid_travora_sharing()
                || offer.requires.len() > 8
                || offer.inventory.len() > 8
                || offer.inventory.iter().any(|rule| {
                    !rule.item.starts_with("oteryn:item.") || rule.minimum > rule.maximum
                })
                || offer.minimum_level == Some(0)
                || offer
                    .maximum_level
                    .is_some_and(|max| offer.minimum_level.is_none_or(|min| max < min))
                || offer.failure_reply.len() > 8
                || offer.failure_reply.iter().any(|line| {
                    line.is_empty() || line.len() > 512 || line.chars().any(char::is_control)
                })
        })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn frosty_opens_the_colour_menu_for_percht_skull() -> Result<(), String> {
        let registered = embedded().ok_or("registered quest offers")?;
        let opening = registered
            .offers
            .iter()
            .find(|offer| offer.matches_npc("oteryn:npc.frosty") && offer.next_topic == 4)
            .ok_or("Frosty's skull offer")?;
        assert!(opening.matches_topic(0));
        assert!(opening.matches_keyword("percht skull"));
        assert!(opening.matches_keyword("skull"));
        Ok(())
    }

    #[test]
    fn travora_sellers_keep_their_shared_quote_and_cancellation() -> Result<(), String> {
        let registered = embedded().ok_or("registered quest offers")?;
        let callbacks = reward_callbacks::load()?;
        let quotes: Vec<_> = registered
            .offers
            .iter()
            .filter(|offer| offer.shared_travora_ticket_dialogue)
            .collect();
        assert_eq!(quotes.len(), 2);
        let sellers: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == "oteryn:quest.travora_ticket")
            .map(|callback| callback.npc.as_str())
            .collect();
        assert_eq!(sellers.len(), 14);
        for seller in sellers {
            let dialogue: Vec<_> = quotes
                .iter()
                .filter(|offer| offer.matches_npc(seller))
                .collect();
            if seller == "oteryn:npc.captain_tiberius" {
                // The authored shared quote does not cover Tiberius.
                assert!(dialogue.is_empty());
                continue;
            }
            assert_eq!(dialogue.len(), 2, "{seller}");
            assert_eq!((dialogue[0].topic, dialogue[0].next_topic), (0, 3810));
            assert_eq!((dialogue[1].topic, dialogue[1].next_topic), (3810, 0));
            assert!(dialogue[0].matches_keyword("ticket"));
            assert!(dialogue[1].matches_keyword("no"));
        }
        assert!(
            quotes
                .iter()
                .all(|offer| !offer.matches_npc("oteryn:npc.gnomally"))
        );
        Ok(())
    }

    #[test]
    fn quest_offers_accept_the_train_size_and_both_premium_spellings() -> Result<(), String> {
        let registered = embedded().ok_or("registered quest offers")?;
        let sources = std::collections::BTreeSet::<_>::from_iter(SOURCES.iter().copied());
        assert_eq!(
            sources.len(),
            SOURCES.len(),
            "each offer shard has one owner"
        );
        let expected: usize = SOURCES
            .iter()
            .copied()
            .chain(
                crate::r4_entries::R4_NPC_OFFERS
                    .iter()
                    .map(|&(_, text)| text),
            )
            .map(|source| serde_json::from_str::<Offers>(source).map(|shard| shard.offers.len()))
            .sum::<Result<_, _>>()
            .map_err(|error| error.to_string())?;
        let rafzan = super::super::offer_match::rafzan_offers().ok_or("Rafzan offers")?;
        assert_eq!(registered.offers.len(), expected + rafzan.offers.len());
        let offers = serde_json::json!({
            "schema": 1,
            "offers": (0..529).map(|next_topic| serde_json::json!({
                "npc": "oteryn:npc.elane",
                "keywords": ["glove"],
                "topic": 0,
                "next_topic": next_topic,
                "storage": [],
                "reply": ["Would you sell it?"],
                (if next_topic % 2 == 0 { "premium" } else { "requires_premium" }): next_topic % 2 != 0
            })).collect::<Vec<_>>(),
        });
        let parsed =
            parse(&[&offers.to_string()], &[]).ok_or("composed offer schema and extent")?;
        assert!(parsed.offers.len() > 512);
        assert!(parse(SOURCES, &[]).is_some_and(|legacy| legacy.offers.len() <= MAX_OFFERS));
        for (index, offer) in parsed.offers.iter().take(529).enumerate() {
            assert_eq!(offer.requires_premium, Some(index % 2 != 0));
        }
        assert!(!valid(
            &vec![parsed.offers[0].clone(); MAX_OFFERS + 1],
            MAX_OFFERS
        ));
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn pirate_and_oriental_offers_accept_the_named_source_materials()
-> Result<(), Box<dyn std::error::Error>> {
    let shared: Offers = serde_json::from_str(SHARED_OFFERS)?;
    for (npc, topic, keywords) in [
        ("duncan", 5, &["hooks", "pirate hooks"][..]),
        ("habdel", 3, &["comb", "mermaid comb", "mermaid's comb"]),
        ("ishina", 3, &["comb", "mermaid comb", "mermaid's comb"]),
    ] {
        let offer = shared
            .offers
            .iter()
            .find(|offer| {
                offer.npc.strip_prefix("oteryn:npc.") == Some(npc)
                    && offer.matches_topic(0)
                    && offer.next_topic == topic
            })
            .ok_or_else(|| format!("source offer for {npc}"))?;
        assert_eq!(offer.keywords, keywords, "{npc}");
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn twenty_miles_assist_is_offered_only_at_the_confirmation_stage()
-> Result<(), Box<dyn std::error::Error>> {
    let offers = embedded().ok_or("embedded quest reward offers")?;
    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let mut tracks = std::collections::BTreeMap::new();
    for (stage, brandon, guardian) in [
        (None, true, false),
        (Some(1), false, true),
        (Some(2), false, false),
    ] {
        if let Some(stage) = stage {
            tracks.insert(
                "oteryn:quest-progress/qc/twenty_miles/stage".to_owned(),
                stage,
            );
        }
        for (npc, expected) in [
            ("oteryn:npc.mr_brandon", brandon),
            ("oteryn:npc.guardian_of_the_deep_seas", guardian),
        ] {
            assert_eq!(
                offers.offers.iter().any(|offer| offer.admits(
                    npc,
                    0,
                    "assist",
                    state.catalogue(),
                    &tracks,
                    None,
                )),
                expected,
                "{npc} at stage {stage:?}"
            );
        }
    }
    Ok(())
}
