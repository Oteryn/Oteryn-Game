//! Core part of `gameplay_transport::npc_command::reward_callbacks`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

#[cfg(any(test, feature = "test-support"))]
pub mod fixture_offers;
pub mod offer_match;
pub mod offer_topic;

use super::quest_dialogue::Choice;
use super::quest_dialogue::Topic;
use super::*;
use oteryn_gameplay_quests::quest::dark_trails::message_contains;
use oteryn_gameplay_quests::quest::reward_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Storage;
use serde::Deserialize;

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
    pub shared_with: Option<String>,
    #[serde(default)]
    pub shared_travora_ticket_dialogue: bool,
    pub keywords: Vec<String>,
    #[serde(default)]
    pub msg_contains: bool,
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    pub topic: u16,
    #[serde(default)]
    pub any_topic: bool,
    #[serde(default)]
    pub crystal_keyword: bool,
    #[serde(default)]
    exclude_topic: Option<u16>,
    #[serde(default)]
    preserve_topic: bool,
    #[serde(default)]
    pub open_shop: bool,
    #[serde(default)]
    pub source_dialogue: bool,
    #[serde(default)]
    pub reward_order: Option<RewardOrder>,
    #[serde(default)]
    pub cooldown: Option<OfferCooldown>,
    pub next_topic: u16,
    #[serde(default)]
    pub weekday: Option<reward_callbacks::RewardWeekday>,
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

impl Offer {
    pub fn choice(&self) -> Choice {
        Choice {
            transition: None,
            next_topic: (!self.preserve_topic).then(|| Topic::from(self.next_topic)),
            reply: self.reply.clone(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    pub fn fixture_reward_callbacks(
        &self,
        rows: Vec<reward_callbacks::RewardCallback>,
    ) -> Result<(), String> {
        self.fixture_callback_rows
            .set(rows)
            .map_err(|_| "reward callback fixture already installed".to_owned())
    }
}

pub fn cledwyn_silver_trade(npc: &str, text: &str) -> bool {
    use oteryn_gameplay_quests::quest::npc_rules::msg_contains;

    npc == "oteryn:npc.cledwyn"
        && msg_contains(text, "silver")
        && !["token", "tokens", "information", "talk"]
            .iter()
            .any(|word| msg_contains(text, word))
}

/// Crystal MsgContains rejects a keyword if any occurrence follows a Lua %w byte.
pub fn crystal_keyword(text: &str, word: &str) -> bool {
    let mut matches = text.match_indices(word);
    let allowed = |(index, _): (usize, &str)| {
        index == 0 || !text.as_bytes()[index - 1].is_ascii_alphanumeric()
    };
    matches.next().is_some_and(allowed) && matches.all(allowed)
}

pub const JORGE: &str = "oteryn:npc.jorge";

pub fn matches_menu_or_exact_keyword(npc: &str, keywords: &[String], text: &str) -> bool {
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
