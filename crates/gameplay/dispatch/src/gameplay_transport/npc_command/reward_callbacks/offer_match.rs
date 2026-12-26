//! Read-only offer admission, shared by NPC prepare and its boundary qualification.
use super::{Offer, Offers};
use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use std::collections::BTreeMap;

// Every speaker has the same offer and cancellation. Their paid confirmation
// remains the separate source-authored reward callback.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TravoraTickets {
    #[serde(rename = "schema")]
    _schema: u16,
    #[serde(rename = "tracks")]
    _tracks: serde::de::IgnoredAny,
    callbacks: Vec<oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback>,
}
// Invalid embedded callbacks are a build defect. Tiberius has separate dialogue.
#[allow(clippy::expect_used)]
static TRAVORA_SELLERS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    let tickets: TravoraTickets = serde_json::from_str(include_str!(
        "../../../../../../../content/quests/npc-callbacks/travora-tickets.json"
    ))
    .expect("invalid Travora tickets");
    let mut sellers: Vec<_> = tickets
        .callbacks
        .into_iter()
        .map(|row| row.npc)
        .filter(|npc| npc != "oteryn:npc.captain_tiberius")
        .collect();
    sellers.sort_unstable();
    sellers
});
#[test]
fn shared_ticket_sellers_are_complete_and_sorted() {
    assert_eq!(TRAVORA_SELLERS.len(), 13);
    assert!(TRAVORA_SELLERS.windows(2).all(|w| w[0] < w[1]));
}

impl Offer {
    pub(super) fn matches_npc(&self, npc: &str) -> bool {
        self.npc == npc
            || self.shared_with.as_deref() == Some(npc)
            || (self.shared_travora_ticket_dialogue
                && TRAVORA_SELLERS
                    .binary_search_by(|key| key.as_str().cmp(npc))
                    .is_ok())
    }

    pub(super) fn valid_travora_sharing(&self) -> bool {
        !self.shared_travora_ticket_dialogue
            || (self.npc == "oteryn:npc.captain_breezelda"
                && self.shared_with.is_none()
                && self.transition.is_none()
                && !self.any_topic
                && self.exclude_topic.is_none()
                && !self.preserve_topic
                && !self.open_shop
                && !self.source_dialogue
                && self.reward_order.is_none()
                && match (self.topic, self.next_topic) {
                    (0, 3810) => self.keywords == ["ticket"],
                    (3810, 0) => self.keywords == ["no"],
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
            if self.npc == "oteryn:npc.zalamon" && text == "wrath mission" {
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
