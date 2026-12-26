//! Read-only offer admission, shared by NPC prepare and its boundary qualification.
use super::{Offer, Offers};
use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use std::collections::BTreeMap;

// Every speaker has the same offer and cancellation. Their paid confirmation
// remains the separate source-authored reward callback.
const TRAVORA_SELLERS: &[&str] = &[
    "oteryn:npc.captain_bluebear",
    "oteryn:npc.captain_breezelda",
    "oteryn:npc.captain_fearless",
    "oteryn:npc.captain_greyhound",
    "oteryn:npc.captain_pelagia",
    "oteryn:npc.captain_seagull",
    "oteryn:npc.captain_seahorse",
    "oteryn:npc.captain_sinbeard",
    "oteryn:npc.captain_waverider",
    "oteryn:npc.charles",
    "oteryn:npc.jack_fate",
    "oteryn:npc.karith",
    "oteryn:npc.petros",
];

impl Offer {
    pub(super) fn matches_npc(&self, npc: &str) -> bool {
        self.npc == npc
            || self.shared_with.as_deref() == Some(npc)
            || (self.shared_travora_ticket_dialogue && TRAVORA_SELLERS.contains(&npc))
    }

    pub(super) fn valid_travora_sharing(&self) -> bool {
        !self.shared_travora_ticket_dialogue
            || (self.npc == OFFER_DIALOGUE.travora_seller
                && self.shared_with.is_none()
                && self.transition.is_none()
                && !self.any_topic
                && self.exclude_topic.is_none()
                && !self.preserve_topic
                && !self.open_shop
                && !self.source_dialogue
                && self.reward_order.is_none()
                && match (self.topic, self.next_topic) {
                    (0, topic) if topic == OFFER_DIALOGUE.travora_topic => {
                        self.keywords == [OFFER_DIALOGUE.ticket]
                    }
                    (topic, 0) if topic == OFFER_DIALOGUE.travora_topic => {
                        self.keywords == [OFFER_DIALOGUE.decline]
                    }
                    _ => false,
                })
    }

    pub(super) fn matches_keyword(&self, text: &str) -> bool {
        if self
            .exclude_keywords
            .iter()
            .any(|word| oteryn_gameplay_quests::quest::npc_rules::msg_contains(text, word))
        {
            return false;
        }
        if self.crystal_keyword {
            if self.npc == OFFER_DIALOGUE.zalamon && text == OFFER_DIALOGUE.exact_phrase {
                return self.keywords.iter().any(|word| word == text);
            }
            self.keywords
                .iter()
                .any(|word| super::crystal_keyword(text, word))
        } else if self.msg_contains {
            self.keywords
                .iter()
                .any(|word| oteryn_gameplay_quests::quest::npc_rules::msg_contains(text, word))
        } else {
            super::matches_menu_or_exact_keyword(&self.npc, &self.keywords, text)
        }
    }

    pub(super) fn admits(
        &self,
        npc: &str,
        topic: u16,
        text: &str,
        catalogue: &QuestStateCatalogue,
        tracks: &BTreeMap<String, i64>,
        quest_now: Option<i64>,
    ) -> bool {
        self.matches_npc(npc)
            && self.matches_topic(topic)
            && self.matches_keyword(text)
            && self.storage.iter().all(|s| {
                tracks
                    .get(&s.track)
                    .copied()
                    .or_else(|| catalogue.track(&s.track).map(|track| track.initial))
                    .is_some_and(|value| (s.minimum..=s.maximum).contains(&value))
            })
            && self.elapsed_at_least.as_ref().is_none_or(|gate| {
                let Some(track) = catalogue.track(&gate.track) else {
                    return false;
                };
                let last = tracks.get(&gate.track).copied().unwrap_or(track.initial);
                quest_now.is_some_and(|now| now.saturating_sub(last) >= i64::from(gate.seconds))
            })
            && self.requires.iter().all(|r| r.holds(catalogue, tracks))
    }
}

pub(super) fn rafzan_offers() -> Option<Offers> {
    let rows: Offers = serde_json::from_str(include_str!(
        "../../../../../../../content/quests/npc-offers/m13-guardcatcher.json"
    ))
    .ok()?;
    (rows.schema == 1).then_some(rows)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OfferDialogue<'a> {
    travora_topic: u16,
    ticket: &'a str,
    decline: &'a str,
    zalamon: &'a str,
    exact_phrase: &'a str,
    travora_seller: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static OFFER_DIALOGUE: std::sync::LazyLock<OfferDialogue<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../../content/quests/offer-dialogue.json"
        ))
        .expect("invalid offer-dialogue content")
    });

#[test]
fn loads_offer_dialogue() {
    assert!(OFFER_DIALOGUE.travora_topic > 0);
}
