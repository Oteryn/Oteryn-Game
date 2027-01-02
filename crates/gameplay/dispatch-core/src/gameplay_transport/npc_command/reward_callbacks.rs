//! Core part of `gameplay_transport::npc_command::reward_callbacks`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening<'a> {
    pub npc: &'a str,
    pub keyword: &'a str,
    pub authored: &'a str,
    pub source: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeywordRule<'a> {
    #[serde(borrow)]
    pub words: Vec<&'a str>,
    pub prefix: Option<&'a str>,
    pub quest: Option<&'a str>,
    pub exclude: Option<&'a str>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RewardDialogue<'a> {
    pub mission_keyword: &'a str,
    pub sinatuki_keyword: &'a str,
    pub grave_report: &'a str,
    pub wayland: &'a str,
    pub storehouse_ready: &'a str,
    pub storehouse_acknowledgement: &'a str,
    pub storehouse_unavailable: &'a str,
    pub twenty_miles: &'a str,
    pub eroth_authored: &'a str,
    pub eroth_legacy: &'a str,
    pub eroth_legacy_track: &'a str,
    pub cartography_map: &'a str,
    pub jorge: &'a str,
    pub storehouse_position: (u16, u16, i8),
    pub guardian_position: (u16, u16, i8),
    pub yeo_position: (u16, u16, i8),
    pub guardian: &'a str,
    pub yeo: &'a str,
    // Crystal ruprecht.lua:136-149, after the independent offer and exchange branches.
    pub ruprecht_story: Vec<&'a str>,
    pub openings: Vec<Opening<'a>>,
    pub reports: std::collections::BTreeMap<&'a str, Vec<&'a str>>,
    pub silver_exclusions: Vec<&'a str>,
    pub map_callbacks: Vec<&'a str>,
    pub first_quote: u16,
    pub last_quote: u16,
    pub yeo_topic: u16,
    pub story_track: &'a str,
    pub story_stages: [i64; 2],
    pub minzy_keywords: Vec<&'a str>,
    pub balance_reply: &'a str,
    pub amulet_started: i64,
    pub amulet_done: i64,
    pub amulet_seconds: i64,
    pub parcel_replies: Vec<&'a str>,
    pub outfit_topic: u16,
    pub addon_topics: [u16; 2],
    pub owned_outfit: &'a str,
    pub missing_outfit: &'a str,
    pub owned_addon: &'a str,
    pub eligible_hand_ins: Vec<&'a str>,
    pub storehouse_access: &'a str,
    pub cledwyn: &'a str,
    pub silver: &'a str,
    pub iriana: &'a str,
    pub rotem: &'a str,
    pub gnomally: &'a str,
    pub items: &'a str,
    pub ruprecht: &'a str,
    pub story_keyword: &'a str,
    pub travora_prefix: &'a str,
    pub passage: &'a str,
    pub eroth: &'a str,
    pub eroth_offer: &'a str,
    pub eroth_mission: &'a str,
    pub invalid_mission: &'a str,
    pub minzy: &'a str,
    pub kit_prompt: &'a str,
    pub amulet: &'a str,
    pub amulet_track: &'a str,
    pub amulet_timer: &'a str,
    pub amulet_owned: &'a str,
    pub ape_start: &'a str,
    pub ape_progress: &'a str,
    pub melchior: &'a str,
    pub appease_greeting: &'a str,
    pub marid_greeting: &'a str,
    pub tome_prefix: &'a str,
    pub roots_report: &'a str,
    pub trooper: &'a str,
    pub parcel_prefix: &'a str,
    pub missing_parcel: &'a str,
    pub parcel_progress: &'a str,
    pub gnommander: &'a str,
    pub low_level: &'a str,
    pub restart_pursuit: &'a str,
    pub statue_talk: &'a str,
    pub dedoras: &'a str,
    pub battle_mage: &'a str,
    pub steel: &'a str,
    pub amount_topic: u16,
    pub present_topic: u16,
    pub storehouse_topic: u16,
    pub cave_topic: u16,
    pub report_topic: u16,
    pub menu_words: std::collections::BTreeMap<&'a str, Vec<&'a str>>,
    pub crystal_callbacks: Vec<&'a str>,
    pub donor_keywords: std::collections::BTreeMap<&'a str, KeywordRule<'a>>,
    pub skjaar: &'a str,
    pub quiz_keyword: &'a str,
    pub spike: &'a str,
    pub hunting_tokens: &'a str,
    pub souvenir: &'a str,
    pub friends_track: &'a str,
    pub purchase_topics: [u16; 2],
    pub friends_first: i64,
    pub friends_last: i64,
    pub wait_reply: &'a str,
    pub range_reply: &'a str,
    pub minimum_reply: &'a str,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static DIALOGUE: std::sync::LazyLock<RewardDialogue<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/reward-dialogue.json"
        ))
        .expect("invalid embedded reward-dialogue")
    });

#[test]
fn loads_reward_dialogue() {
    assert!(
        DIALOGUE
            .openings
            .iter()
            .all(|opening| !opening.authored.is_empty())
            && !DIALOGUE.parcel_replies.is_empty()
            && !DIALOGUE.ruprecht_story.is_empty()
    );
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixture_offers;
pub mod offer_match;
pub mod offer_reply;
pub mod offer_topic;

use super::quest_dialogue::Choice;
use super::quest_dialogue::Topic;
#[cfg(any(test, feature = "test-support"))]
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
pub struct MountRequirement {
    pub key: String,
    pub owned: bool,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    #[serde(default)]
    pub account_mount: Option<MountRequirement>,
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
    /// Close this question on a reply that matches no confirmation.
    #[serde(default)]
    pub cancel_reply: Option<String>,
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
    /// Conditions the speaker must show now: Tim asks a sober player nothing.
    #[serde(default)]
    pub requires_actor_conditions: Vec<reward_callbacks::ActorConditionRequirement>,
    #[serde(default)]
    pub reply_count: Option<ReplyCount>,
    /// `$remaining` in a line is the time left until `seconds` after `track`.
    #[serde(default)]
    pub reply_remaining: Option<ElapsedRequirement>,
}

/// `$count` in a line is the saved value of `track`; `$missing` is what it lacks to `target`.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyCount {
    pub track: String,
    #[serde(default)]
    pub target: Option<i64>,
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

    npc == DIALOGUE.cledwyn
        && msg_contains(text, DIALOGUE.silver)
        && !DIALOGUE
            .silver_exclusions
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

pub fn matches_menu_or_exact_keyword(npc: &str, keywords: &[String], text: &str) -> bool {
    if npc == DIALOGUE.skjaar {
        // The key prompt can restart the quiz at any topic, including a paid confirmation.
        if crystal_keyword(text, DIALOGUE.quiz_keyword) {
            return keywords.iter().any(|word| word == DIALOGUE.quiz_keyword);
        }
        return keywords.iter().any(|word| crystal_keyword(text, word));
    }
    keywords.iter().any(|word| {
        word == text
            || (DIALOGUE
                .menu_words
                .get(npc)
                .is_some_and(|words| words.contains(&word.as_str()))
                && message_contains(text, word))
            || (npc == DIALOGUE.jorge && word == DIALOGUE.souvenir && message_contains(text, word))
    })
}
