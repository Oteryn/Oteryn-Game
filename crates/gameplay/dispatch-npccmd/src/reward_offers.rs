//! Bounded catalogue and matching rules for quest reward offers.
use oteryn_gameplay_quests::quest::reward_callbacks;
use oteryn_gameplay_quests::quest::{dark_trails::message_contains, world_callbacks::Storage};
use serde::Deserialize;

#[cfg(test)]
mod any_topic_tests;
#[cfg(test)]
mod matching_tests;
pub mod offer_match;
pub mod offer_topic;
pub mod offers;

pub fn validate_quest_reward_offers() -> bool {
    offers::embedded().is_some()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offers {
    pub schema: u32,
    pub offers: Vec<Offer>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferCooldown {
    pub track: String,
    pub seconds: u32,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub npc: String,
    #[serde(default)]
    shared_with: Option<String>,
    #[serde(default)]
    shared_travora_ticket_dialogue: bool,
    pub keywords: Vec<String>,
    #[serde(default)]
    msg_contains: bool,
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    pub topic: u16,
    #[serde(default)]
    any_topic: bool,
    #[serde(default)]
    crystal_keyword: bool,
    #[serde(default)]
    exclude_topic: Option<u16>,
    #[serde(default)]
    pub preserve_topic: bool,
    #[serde(default)]
    pub open_shop: bool,
    #[serde(default)]
    pub source_dialogue: bool,
    #[serde(default)]
    pub reward_order: Option<RewardOrder>,
    #[serde(default)]
    pub cooldown: Option<OfferCooldown>,
    pub next_topic: u16,
    // A dialogue alias can select the NPC's existing fenced reward callback.
    #[serde(default)]
    pub transition: Option<String>,
    pub storage: Vec<Storage>,
    #[serde(default)]
    pub requires: Vec<reward_callbacks::TrackRequirement>,
    #[serde(default)]
    pub inventory: Vec<reward_callbacks::InventoryRequirement>,
    pub reply: Vec<String>,
    #[serde(default)]
    pub minimum_level: Option<u32>,
    #[serde(default, alias = "premium")]
    pub requires_premium: Option<bool>,
    #[serde(default)]
    pub elapsed_at_least: Option<ElapsedRequirement>,
    #[serde(default)]
    pub maximum_level: Option<u32>,
    #[serde(default)]
    pub failure_reply: Vec<String>,
    #[serde(default)]
    pub failure_topic: Option<u16>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElapsedRequirement {
    pub track: String,
    pub seconds: u32,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RewardOrder {
    Before,
    Alongside,
}

/// Crystal MsgContains rejects a keyword if any occurrence follows a Lua %w byte.
pub fn crystal_keyword(text: &str, word: &str) -> bool {
    let mut matches = text.match_indices(word);
    let allowed = |(index, _): (usize, &str)| {
        index == 0 || !text.as_bytes()[index - 1].is_ascii_alphanumeric()
    };
    matches.next().is_some_and(allowed) && matches.all(allowed)
}

const JORGE: &str = "oteryn:npc.jorge";

fn matches_menu_or_exact_keyword(npc: &str, keywords: &[String], text: &str) -> bool {
    if npc == "oteryn:npc.skjaar" {
        // The key prompt can restart the quiz at any topic, including a paid confirmation.
        if crystal_keyword(text, "key") {
            return keywords.iter().any(|word| word == "key");
        }
        return keywords.iter().any(|word| crystal_keyword(text, word));
    }
    keywords.iter().any(|word| {
        word == text
            || (matches!(
                (npc, word.as_str()),
                (
                    "oteryn:npc.gnomargery",
                    "deliver" | "delivery" | "temperature" | "report"
                ) | ("oteryn:npc.gnomilly", "track" | "tracking" | "report")
            ) && message_contains(text, word))
            || (npc == JORGE && word == "souvenir" && message_contains(text, word))
    })
}

pub fn matches_reward_keyword(callback: &reward_callbacks::RewardCallback, text: &str) -> bool {
    if matches!(
        callback.key.as_str(),
        "oteryn:quest-reward/shirith-key-3033"
            | "oteryn:quest-reward/l6-mad-mage-prisoner-apples"
            | "oteryn:quest-reward/l6-mad-mage-prisoner-key"
    ) {
        return callback
            .keywords
            .iter()
            .any(|word| crystal_keyword(text, word));
    }
    if callback.npc == "oteryn:npc.skjaar" {
        return matches_menu_or_exact_keyword(&callback.npc, &callback.keywords, text);
    }
    if callback.quest == "oteryn:quest.spike_task"
        && matches!(
            callback.npc.as_str(),
            "oteryn:npc.gnomilly" | "oteryn:npc.gnombold" | "oteryn:npc.gnomargery"
        )
    {
        return callback
            .keywords
            .iter()
            .any(|word| crystal_keyword(text, word));
    }
    if callback.keywords.iter().any(|word| {
        let donor_keyword = match callback.npc.as_str() {
            "oteryn:npc.cael" => {
                word == "yes"
                    && callback
                        .key
                        .starts_with("oteryn:quest-reward/l2-cael-tome-")
            }
            "oteryn:npc.gnommander" => {
                word == "yes"
                    && callback
                        .key
                        .starts_with("oteryn:quest-reward/l12-cave-explorer-")
            }
            "oteryn:npc.chavis" => matches!(word.as_str(), "food" | "yes"),
            "oteryn:npc.curos" => word == "mission",
            "oteryn:npc.zalamon" => {
                callback.quest == "oteryn:quest.children_of_the_revolution_quest"
                    && text != "wrath mission"
                    && matches!(word.as_str(), "mission" | "yes")
            }
            _ => false,
        };
        donor_keyword && crystal_keyword(text, word)
    }) {
        return true;
    }
    if callback.npc == "oteryn:npc.gnome_trooper"
        && callback
            .key
            .starts_with("oteryn:quest-reward/l12-spike-parcel-")
    {
        return callback
            .keywords
            .iter()
            .any(|word| message_contains(text, word));
    }
    if callback.npc == JORGE
        && callback.quest == "oteryn:quest.hunting_for_tokens"
        && matches!(callback.topic, 1 | 101)
        && callback.give.is_some()
    {
        // Jorge opens the menu before checking item names, even at the purchase topic.
        return !message_contains(text, "souvenir")
            && callback
                .keywords
                .iter()
                .any(|word| message_contains(text, word));
    }
    callback.matches_keyword(text)
        || (callback.npc == JORGE
            && callback.exclude_keywords.is_empty()
            && matches_menu_or_exact_keyword(&callback.npc, &callback.keywords, text))
}
