//! One bounded offer catalogue for both fact selection and dialogue routing.
use super::*;

use std::borrow::Cow;
use std::sync::OnceLock;

#[cfg(test)]
#[path = "r4a3_offer_entries.rs"]
mod r4a3_offer_entries;

// Bound the composed catalogue, including the offers in the Shaman test overlay
// (the q115 offers, the 31 Gravedigger of Drefia offers and the 12 Dark Trails
// offers among them). q115 train 2 adds 32: 14 Threatened Dreams, 14 shared reward,
// 2 Frosty and 2 Within the Tides offers. Recounted on the train merged with
// origin/staging 06e9e18eed.
// Gunther adds two Podzilla offers; q115 train 6 adds the Dream Master offer.
// q115 train 4 adds 3 Rookie Guard offers (m09-rookie).
// JQ adds two Dream Master offers for the post-report pledge.
// The full-journey train adds 74, mostly quest contacts: 984 rows, the Rafzan offer
// and the 10 Shaman overlay offers.
// The quest repairs add 3 shared rows, a Spirithunters row and 3 classic mission rows
// for One-Eyed Joe: 991 rows, the Rafzan offer and the 10 Shaman overlay offers.
const MAX_OFFERS: usize = 1200;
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
    include_str!("../../../../../../../content/quests/npc-offers/emael-catalysts.json"),
    include_str!("../../../../../../../content/quests/npc-offers/explorer-society.json"),
    include_str!("../../../../../../../content/quests/npc-offers/frosty-sleighs.json"),
    include_str!("../../../../../../../content/quests/npc-offers/horse-station.json"),
    include_str!("../../../../../../../content/quests/npc-offers/gravedigger-of-drefia.json"),
    include_str!("../../../../../../../content/quests/npc-offers/l6-stories.json"),
    include_str!("../../../../../../../content/quests/npc-offers/m09-rookie.json"),
    include_str!("../../../../../../../content/quests/npc-offers/m16-targuna-marker.json"),
    include_str!("../../../../../../../content/quests/npc-offers/make-believe.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qc-programmes.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qc-twenty-miles.json"),
    include_str!("../../../../../../../content/quests/npc-offers/nomads-land.json"),
    include_str!("../../../../../../../content/quests/npc-offers/podzilla-rathleton.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qd-steal-from-thieves.json"),
    include_str!("../../../../../../../content/quests/npc-offers/q115-pits.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qnpcfx-koshei.json"),
    include_str!("../../../../../../../content/quests/npc-offers/qnpcfx-m10.json"),
    include_str!("../../../../../../../content/quests/npc-offers/rookgaard-exchanges.json"),
    include_str!("../../../../../../../content/quests/npc-offers/rotten-blood.json"),
    include_str!("../../../../../../../content/quests/npc-offers/spirithunters.json"),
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
    include_str!("../../../../../../../content/quests/npc-offers/unnatural-selection-journey.json"),
    include_str!("../../../../../../../content/quests/npc-offers/vampire-hunter.json"),
    include_str!("../../../../../../../content/quests/npc-offers/within-the-tides.json"),
    include_str!("../../../../../../../content/quests/npc-offers/world-contributions.json"),
    include_str!("../../../../../../../content/quests/npc-offers/wrath-city.json"),
];

pub(super) fn load<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
) -> Option<Cow<'static, [Offer]>> {
    let offers = embedded()?;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = admission;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(rows) = admission.host.npc_conversations().fixture_offer_rows.get() {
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
        .get_or_init(|| {
            compose(SOURCES, crate::r4_entries::R4_NPC_OFFERS)
                .inspect_err(|reason| {
                    // One bad row closes every quest offer, so the log names it.
                    super::super::host::operator_event(&format!(
                        "event=npc_offers_refused reason={reason}"
                    ));
                })
                .ok()
        })
        .as_ref()
}

#[cfg(test)]
fn parse(sources: &[&str], entries: &[(&str, &str)]) -> Option<Offers> {
    compose(sources, entries).ok()
}

fn compose(sources: &[&str], entries: &[(&str, &str)]) -> Result<Offers, String> {
    let mut offers = Offers {
        schema: 1,
        offers: Vec::new(),
    };
    for source in sources {
        offers.offers.extend(parse_document(source)?.offers);
    }
    offers
        .offers
        .extend(super::offer_match::rafzan_offers().ok_or("rafzan")?.offers);
    if !valid(&offers.offers, MAX_OFFERS) {
        return Err(format!("base_rows count={}", offers.offers.len()));
    }
    let entry_start = offers.offers.len();
    for &(entry, source) in entries {
        for offer in parse_document(source)?.offers {
            if offers.offers.len() - entry_start >= MAX_ENTRY_OFFERS {
                return Err(format!("entry_budget entry={entry}"));
            }
            if offers
                .offers
                .iter()
                .any(|existing| same_offer_event(existing, &offer))
            {
                return Err(format!(
                    "same_event entry={entry} npc={} keywords={:?} topic={:?}",
                    offer.npc, offer.keywords, offer.topic
                ));
            }
            offers.offers.push(offer);
        }
    }
    if !valid(&offers.offers[entry_start..], MAX_ENTRY_OFFERS) {
        return Err("entry_row".into());
    }
    Ok(offers)
}

fn parse_document(source: &str) -> Result<Offers, String> {
    let document: Offers =
        serde_json::from_str(source).map_err(|error| format!("document error={error}"))?;
    if document.schema != 1 {
        return Err("document_schema".into());
    }
    Ok(document)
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
        && !never_together(left, right)
        && (matches_phrase(left) && matches_phrase(right)
            || left
                .keywords
                .iter()
                .chain(&right.keywords)
                .any(|word| left.matches_keyword(word) && right.matches_keyword(word)))
}

/// Two rows of one saved track that hold in separate ranges are a greeting or question by
/// quest state: one player never meets both.
fn never_together(left: &Offer, right: &Offer) -> bool {
    fn ranges(offer: &Offer) -> impl Iterator<Item = (&str, i64, i64)> {
        offer
            .storage
            .iter()
            .map(|gate| (gate.track.as_str(), gate.minimum, gate.maximum))
            .chain(
                offer
                    .requires
                    .iter()
                    .map(|gate| (gate.track.as_str(), gate.minimum, gate.maximum)),
            )
    }
    if let (Some(a), Some(b)) = (&left.account_mount, &right.account_mount)
        && a.key == b.key
        && a.owned != b.owned
    {
        return true;
    }
    ranges(left).any(|(track, minimum, maximum)| {
        ranges(right).any(|(other, low, high)| track == other && (maximum < low || high < minimum))
    }) || left
        .requires_premium
        .zip(right.requires_premium)
        .is_some_and(|(left, right)| left != right)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OffersContent {
    #[serde(rename = "source")]
    _source: &'static str,
    phrases: [(&'static str, Vec<&'static str>); 2],
    weekday: &'static str,
    leader: &'static str,
    shared_leader: &'static str,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static MATCHING: std::sync::LazyLock<OffersContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/npcs/offer-matching.json"
    ))
    .expect("invalid offers content")
});

#[test]
fn every_registered_offer_is_admitted() -> Result<(), String> {
    compose(SOURCES, crate::r4_entries::R4_NPC_OFFERS).map(drop)
}

#[test]
fn offers_content_invariants() {
    assert_eq!(MATCHING.phrases.len() + super::DIALOGUE.menu_words.len(), 4);
    assert!(
        MATCHING
            .phrases
            .iter()
            .all(|(key, _)| !super::DIALOGUE.menu_words.contains_key(key))
    );
    assert!(
        MATCHING
            .phrases
            .iter()
            .enumerate()
            .all(|(i, row)| !MATCHING.phrases[..i].iter().any(|prior| prior.0 == row.0))
    );
}

fn matches_phrase(offer: &Offer) -> bool {
    offer.keywords.iter().any(|word| {
        offer.msg_contains
            || offer.crystal_keyword
            || super::DIALOGUE
                .menu_words
                .get(offer.npc.as_str())
                .is_some_and(|words| words.contains(&word.as_str()))
            || MATCHING.phrases.iter().any(|(npc, words)| {
                *npc == offer.npc && (words.is_empty() || words.contains(&word.as_str()))
            })
    })
}

fn valid(offers: &[Offer], capacity: usize) -> bool {
    offers.len() <= capacity
        && !offers.iter().any(|offer| {
            // Only Rashid's offers follow a weekday. Only the two Explorer
            // Society leaders share these source offers.
            (offer.weekday.is_some() && offer.npc != MATCHING.weekday)
                || offer.shared_with.as_deref().is_some_and(|other| {
                    offer.npc != MATCHING.leader || other != MATCHING.shared_leader
                })
                || !offer.valid_travora_sharing()
                || offer
                    .account_mount
                    .as_ref()
                    .is_some_and(|m| !m.key.starts_with("oteryn:content.mount."))
                || offer.requires.len() > 8
                || offer.inventory.len() > 8
                || offer.inventory.iter().any(|rule| {
                    !rule.item.starts_with("oteryn:item.") || rule.minimum > rule.maximum
                })
                || offer.minimum_level == Some(0)
                || offer
                    .maximum_level
                    .is_some_and(|max| offer.minimum_level.is_none_or(|min| max < min))
                || !offer.valid_reply_tokens()
                || offer.failure_reply.len() > 8
                || offer.failure_reply.iter().any(|line| {
                    line.is_empty() || line.len() > 512 || line.chars().any(char::is_control)
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_shard_may_greet_by_quest_state_but_not_twice_for_one_state() {
        let shard = |second: &str| {
            format!(
                r#"{{"schema":1,"offers":[
                    {{"npc":"oteryn:npc.gb_fixture","keywords":["hi"],"topic":0,"next_topic":0,
                      "storage":[{{"track":"fixture/stage","minimum":0,"maximum":0,"set":0}}],
                      "reply":["Who are you?"]}},
                    {{"npc":"oteryn:npc.gb_fixture","keywords":["hi"],"topic":0,"next_topic":0,
                      "storage":[{second}],"reply":["You again."]}}]}}"#
            )
        };
        let later = shard(r#"{"track":"fixture/stage","minimum":1,"maximum":9,"set":1}"#);
        assert!(parse(&[], &[("gb", later.as_str())]).is_some());
        let same = shard(r#"{"track":"fixture/stage","minimum":0,"maximum":9,"set":1}"#);
        assert!(parse(&[], &[("gb", same.as_str())]).is_none());
        let other = shard(r#"{"track":"fixture/other","minimum":1,"maximum":9,"set":1}"#);
        assert!(parse(&[], &[("gb", other.as_str())]).is_none());
    }

    #[test]
    fn offer_budget_covers_train_nine_with_the_shaman_candidate_shard() -> Result<(), String> {
        let shaman =
            include_str!("../../../../../../../content/quests/npc-offers/shaman-outfits.json");
        let mut sources = SOURCES.to_vec();
        sources.push(shaman);
        let entries = crate::r4_entries::R4_NPC_OFFERS;
        // Chondur's any-topic Stampor prompt overlaps the held Shaman phrases.
        // Production must reject that collision even though the fixture fits.
        assert_eq!(
            compose(&sources, entries).err().as_deref(),
            Some(
                r#"same_event entry=r4_stampor_mount.json npc=oteryn:npc.chondur keywords=["stampor", "mount"] topic=0"#
            )
        );
        let base = compose(&sources, &[])?;
        let live = embedded().ok_or("registered quest offers")?;
        let mut composed = compose(SOURCES, entries)?;
        let candidate = parse_document(shaman)?;
        assert_eq!(candidate.offers.len(), 10);
        // As in load(), fixture offers are appended after the live entry checks.
        composed.offers.extend(candidate.offers);
        assert!(valid(&composed.offers, MAX_OFFERS + MAX_ENTRY_OFFERS));
        assert_eq!(composed.offers.len(), live.offers.len() + 10);
        assert_eq!(base.offers.len(), compose(SOURCES, &[])?.offers.len() + 10);
        assert!(composed.offers.len() > live.offers.len());
        Ok(())
    }

    #[test]
    fn rookie_guard_opens_with_yes_or_mission_before_confirmation() -> Result<(), String> {
        let registered = embedded().ok_or("registered quest offers")?;
        let openings: Vec<_> = registered
            .offers
            .iter()
            .filter(|offer| {
                offer.matches_npc("oteryn:npc.vascalir")
                    && offer.matches_topic(0)
                    && offer.next_topic == 2
            })
            .collect();
        assert_eq!(openings.len(), 2);
        for offer in &openings {
            assert!(offer.matches_keyword("yes"));
            assert!(offer.matches_keyword("mission"));
        }
        assert!(
            openings
                .iter()
                .any(|offer| offer.maximum_level == Some(5) && !offer.failure_reply.is_empty())
        );
        assert!(openings.iter().any(|offer| offer.maximum_level.is_none()));
        Ok(())
    }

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
    fn emael_catalysts_quote_only_the_two_admitted_paid_recipes() -> Result<(), String> {
        const EMAEL: &str = "oteryn:npc.emael";
        let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        let tracks = std::collections::BTreeMap::new();
        let offers = &embedded().ok_or("registered quest offers")?.offers;
        let offer = |topic, text| {
            let mut matching = offers
                .iter()
                .filter(|offer| offer.admits(EMAEL, topic, text, catalogue, &tracks, None));
            let first = matching.next()?;
            assert!(
                matching.next().is_none(),
                "ambiguous Emael offer: {topic}/{text}"
            );
            Some(first.next_topic)
        };
        assert_eq!(offer(0, "catalyst"), Some(1));
        assert_eq!(offer(1, "no"), Some(0));

        let callbacks = reward_callbacks::offered_for(catalogue)?;
        let emael: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.npc == EMAEL)
            .collect();
        assert_eq!(emael.len(), 2);
        for (keyword, topic, item, count) in [
            ("lesser", 2, "oteryn:item.tibia.i54266", 20),
            ("proficiency", 3, "oteryn:item.tibia.i51588", 4),
        ] {
            assert_eq!(offer(0, keyword), None);
            assert_eq!(offer(1, keyword), Some(topic));
            assert_eq!(offer(topic, "no"), Some(0));
            assert_eq!(offer(topic, "yes"), None);
            let callback = emael
                .iter()
                .find(|callback| callback.topic == topic)
                .ok_or_else(|| format!("missing paid confirmation for {keyword}"))?;
            assert_eq!(
                callback.key,
                format!("oteryn:quest-reward/emael/{keyword}-catalysts")
            );
            assert!(super::super::matches_reward_keyword(callback, "yes"));
            assert!(!super::super::matches_reward_keyword(callback, "no"));
            assert_eq!(callback.take.len(), 1);
            assert_eq!(callback.take[0].item, item);
            assert_eq!(callback.take[0].count, count);
            let reward = callback.give.as_ref().ok_or("greater catalyst reward")?;
            assert_eq!(
                (reward.item.as_str(), reward.count),
                ("oteryn:item.tibia.i51589", 1)
            );
            assert_eq!(callback.next_topic, topic);
            assert!(callback.repeatable && callback.clear_topic_on_refusal);
            assert!(!callback.completes);
            assert!(callback.storage.is_empty() && callback.state_ops.is_empty());
        }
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

#[cfg(test)]
#[test]
fn unsafe_release_compass_offer_routes_to_the_paid_confirmation() -> Result<(), String> {
    let npc = "oteryn:npc.andrew_lyze";
    let offers = embedded().ok_or("offers")?;
    let next = |topic, word: &str| {
        offers
            .offers
            .iter()
            .find(|o| {
                o.npc == npc
                    && o.reward_order == Some(RewardOrder::Before)
                    && o.matches_topic(topic)
                    && o.matches_keyword(word)
            })
            .map(|o| o.next_topic)
    };
    assert_eq!(next(0, "compass"), Some(50));
    assert_eq!(next(50, "sell"), Some(51));
    assert_eq!(next(0, "sell"), None);
    let rows = reward_callbacks::load()?;
    let sale = rows
        .iter()
        .find(|c| c.npc == npc && c.topic == 51 && c.matches_keyword("yes"))
        .ok_or("sale")?;
    assert!(sale.repeatable);
    assert_eq!(sale.failure_topic, Some(0));
    assert_eq!(next(sale.next_topic, "down"), Some(0));
    Ok(())
}
