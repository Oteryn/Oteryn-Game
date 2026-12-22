//! NPC talk over the chat path (NPC-TALK-1, CHAT-0 §3, NPC-0 §3.3).
//!
//! A `say` near a runtime NPC is answered by that NPC from catalogue data: a greeting starts a
//! conversation, a topic keyword answers while the speaker stays in range, a farewell ends it.
//! The reply is an ordinary local line spoken by the NPC, so it reaches every session that hears
//! the NPC. Trade and bank are not here (NPC-TRADE-1, BANK-NPC-1). Nothing is durable.

use std::collections::HashMap;

mod caller_scope;
mod dark_trails;
#[cfg(test)]
mod entry_tests;
mod isle_of_evil;
mod literal_contacts;
mod questpc7_reward_bounds;
mod regional_contacts;
#[cfg(test)]
mod regional_tests;
mod sell_prices;
mod source_dialogue;
#[cfg(test)]
mod source_dialogue_tests;
#[cfg(test)]
mod talk_capture_tests;
mod world_change_journals;

use crate::content::{NpcServiceModel, ProjectV2ServiceOffer};
use crate::foundation::speech::ChatPosition;
use crate::greeting::{DEFAULT_TALK_RANGE, contains_words, words};
use crate::greeting::{GreetingNpc, greeted_npc, matches_greeting};
use crate::r4_entries::{R4_DIALOGUES_QUESTS, R4_NPC_CALLBACKS};

/// Words that start a conversation, until an NPC carries its own.
const GREETINGS: [&str; 3] = ["hi", "hello", "hail"];
/// Words that end a conversation.
const FAREWELLS: [&str; 3] = ["bye", "farewell", "goodbye"];
/// Words that ask what the NPC offers.
const TOPICS: [&str; 4] = ["job", "offer", "trade", "travel"];

// TibiaWiki Lubo transcript; the Fandom archive's Paradox Tower spoiler also records
// this greeting and the cottage conversation. The native callback owns "stable".
const LUBO: &str = "oteryn:npc.lubo";
const LUBO_GREET: &str = "Welcome to my adventurer shop, |PLAYERNAME|! What do you need?";

fn lubo_story_keywords() -> Vec<crate::content::ProjectV2DialogueKeyword> {
    [
        (
            "crunor's cottage",
            "Ah yes, I remember my grandfather talking about that name. This house used to be an inn a long time ago. My family bought it from some of these flower guys.",
        ),
        (
            "flower guys",
            "Oh, I mean druids of course. They sold the cottage to my family after some of them died in an accident or something like that.",
        ),
        (
            "accident",
            "As far as I can remember the story, a pet escaped its stable behind the inn. It got somehow involved with powerful magic at a ritual and was transformed in some way.",
        ),
    ]
    .into_iter()
    .map(|(trigger, reply)| crate::content::ProjectV2DialogueKeyword {
        key: trigger.into(),
        triggers: vec![trigger.into()],
        reply: vec![reply.into()],
        fallback: false,
        links: Vec::new(),
        only_focus: true,
        only_unfocus: false,
        reset: false,
        ungreet: false,
        move_up: None,
        children: Vec::new(),
    })
    .collect()
}

const REWARD_CALLBACKS: &[&str] = &[
    include_str!("../../../../content/quests/chosen-reward-callbacks.json"),
    include_str!("../../../../content/quests/npc-callbacks/qc-programmes.json"),
    include_str!("../../../../content/quests/npc-callbacks/qc-twenty-miles.json"),
    include_str!("../../../../content/quests/npc-callbacks/ape-city.json"),
    include_str!("../../../../content/quests/npc-callbacks/beginning.json"),
    include_str!("../../../../content/quests/npc-callbacks/battle-mage-completions.json"),
    include_str!("../../../../content/quests/npc-callbacks/warrior-completions.json"),
    include_str!("../../../../content/quests/npc-callbacks/qd-sams-old-backpack.json"),
    include_str!("../../../../content/quests/npc-callbacks/qd-steal-from-thieves.json"),
    include_str!("../../../../content/quests/npc-callbacks/q115-pits.json"),
    include_str!("../../../../content/quests/npc-callbacks/qnpcfx-koshei.json"),
    include_str!("../../../../content/quests/npc-callbacks/qnpcfx-m10.json"),
    include_str!("../../../../content/quests/npc-callbacks/rookgaard-exchanges.json"),
    include_str!("../../../../content/quests/npc-callbacks/m39-stories.json"),
    include_str!("../../../../content/quests/npc-callbacks/nomads-land.json"),
    include_str!("../../../../content/quests/npc-callbacks/numbered-keys.json"),
    include_str!("../../../../content/quests/shared-reward-callbacks.json"),
    include_str!("../../../../content/quests/npc-callbacks/wrath-city.json"),
    include_str!("../../../../content/quests/npc-callbacks/outfit-completions.json"),
    include_str!("../../../../content/quests/npc-callbacks/questpc7-programmes.json"),
    include_str!("../../../../content/quests/npc-callbacks/token-exchanges.json"),
    include_str!("../../../../content/quests/npc-callbacks/classic-quest-rewards.json"),
    include_str!("../../../../content/quests/npc-callbacks/classic-quests.json"),
    include_str!("../../../../content/quests/npc-callbacks/classic-missions.json"),
    include_str!("../../../../content/quests/npc-callbacks/emael-catalysts.json"),
    include_str!("../../../../content/quests/npc-callbacks/fibula.json"),
    include_str!("../../../../content/quests/npc-callbacks/hunting-tasks.json"),
    include_str!("../../../../content/quests/npc-callbacks/l13-outfits.json"),
    include_str!("../../../../content/quests/npc-callbacks/l2-ready-stories.json"),
    include_str!("../../../../content/quests/npc-callbacks/l6-stories.json"),
    include_str!("../../../../content/quests/npc-callbacks/last-creep.json"),
    include_str!("../../../../content/quests/npc-callbacks/m09-rookie.json"),
    include_str!("../../../../content/quests/npc-callbacks/m13-goblin-capture.json"),
    include_str!("../../../../content/quests/npc-callbacks/m16-targuna-marker.json"),
    include_str!("../../../../content/quests/npc-callbacks/newhaven-gustavo.json"),
    include_str!("../../../../content/quests/npc-callbacks/lantern-standard.json"),
    include_str!("../../../../content/quests/npc-callbacks/quest-contacts.json"),
    include_str!("../../../../content/quests/npc-callbacks/radiant-expedition.json"),
    include_str!("../../../../content/quests/npc-callbacks/spirithunters.json"),
    include_str!("../../../../content/quests/npc-callbacks/tibia-tales.json"),
    include_str!("../../../../content/quests/npc-callbacks/travora-tickets.json"),
    include_str!("../../../../content/quests/npc-callbacks/wrath-payback.json"),
];
#[cfg(test)]
mod m09_rookie_tests;
const REWARD_GREETINGS: &[&str] = &[
    include_str!("../../../../content/dialogues/quests/chosen-reward-greetings.json"),
    include_str!("../../../../content/dialogues/quests/classic-quest-greetings.json"),
    include_str!("../../../../content/dialogues/quests/qd-greetings.json"),
    include_str!("../../../../content/dialogues/quests/qnpcfx-m10-greetings.json"),
    include_str!("../../../../content/dialogues/quests/shared-reward-greetings.json"),
    include_str!("../../../../content/dialogues/quests/classic-mission-greetings.json"),
    include_str!("../../../../content/dialogues/quests/l6-story-greetings.json"),
    include_str!("../../../../content/dialogues/quests/last-creep-greetings.json"),
    include_str!("../../../../content/dialogues/quests/m09-rookie-greetings.json"),
    include_str!("../../../../content/dialogues/quests/nomads-land-greetings.json"),
    include_str!("../../../../content/dialogues/quests/questpc5-targuna-map-greetings.json"),
    include_str!("../../../../content/dialogues/quests/m13-goblin-greetings.json"),
    include_str!("../../../../content/dialogues/quests/quest-contact-greetings.json"),
    include_str!("../../../../content/dialogues/quests/tibia-tales-greetings.json"),
];

mod quest_merchant;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RewardMessages {
    npc: String,
    greet: String,
    farewell: String,
    walkaway: String,
    #[serde(default)]
    greeting_words: Vec<String>,
    #[serde(default, rename = "sources")]
    _sources: serde::de::IgnoredAny,
    /// Set for a row of a Quest entry document.
    #[serde(skip)]
    entry: bool,
}

fn load_reward_messages(entries: &[(&str, &str)]) -> Result<Vec<RewardMessages>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Document {
        schema: u32,
        npcs: Vec<RewardMessages>,
    }
    let mut rows = Vec::new();
    let mut keys = std::collections::BTreeSet::new();
    let listed = REWARD_GREETINGS
        .iter()
        .map(|text| ("listed greeting", *text, false));
    let entries = entries.iter().map(|(name, text)| (*name, *text, true));
    for (name, source, entry) in listed.chain(entries) {
        let document =
            serde_json::from_str::<Document>(source).map_err(|error| format!("{name}: {error}"))?;
        if document.schema != 1 {
            return Err(format!("{name}: greeting schema"));
        }
        for row in document.npcs {
            if !keys.insert(row.npc.clone()) {
                return Err(format!("{name}: duplicate greeting {}", row.npc));
            }
            // The greeting matcher never matches an alias without a letter or digit.
            if row
                .greeting_words
                .iter()
                .any(|alias| words(alias).is_empty())
            {
                return Err(format!("{name}: empty greeting word for {}", row.npc));
            }
            rows.push(RewardMessages { entry, ..row });
        }
    }
    if rows.len() > 256 {
        return Err("greeting bounds".into());
    }
    Ok(rows)
}

fn reward_greetings() -> Result<&'static [RewardMessages], &'static str> {
    static DATA: std::sync::OnceLock<Result<Vec<RewardMessages>, String>> =
        std::sync::OnceLock::new();
    DATA.get_or_init(|| load_reward_messages(R4_DIALOGUES_QUESTS))
        .as_ref()
        .map(Vec::as_slice)
        .map_err(String::as_str)
}

/// A greeting opens a reward contact. An entry greeting also opens an NPC that the caller
/// admits, such as one known only through an authored binding.
fn admitted_messages<'a>(
    greetings: &'a [RewardMessages],
    key: &str,
    native_npcs: &[&str],
) -> Option<&'a RewardMessages> {
    greetings.iter().find(|row| row.npc == key).filter(|row| {
        reward_callback_npc(key)
            || quest_merchant::contains(key)
            || (row.entry && native_npcs.contains(&key))
    })
}

#[cfg(test)]
fn reward_messages(key: &str) -> Option<&'static RewardMessages> {
    admitted_messages(reward_greetings().unwrap_or_default(), key, &[])
}

// Project only the identities here. The Quest loader owns validation of the
// complete callback; admitting a greeting grants no durable reward authority.
fn load_reward_callback_npcs(
    entries: &[(&str, &str)],
) -> Result<std::collections::BTreeSet<String>, String> {
    #[derive(serde::Deserialize)]
    struct Document {
        schema: u32,
        callbacks: Vec<Identity>,
    }
    #[derive(serde::Deserialize)]
    struct Identity {
        npc: String,
    }
    let sources = REWARD_CALLBACKS.len() + entries.len();
    let mut count = 0_usize;
    let mut keys = std::collections::BTreeSet::new();
    let listed = REWARD_CALLBACKS
        .iter()
        .map(|text| ("listed callbacks", *text));
    for (name, source) in listed.chain(entries.iter().copied()) {
        let document =
            serde_json::from_str::<Document>(source).map_err(|error| format!("{name}: {error}"))?;
        if document.schema != 1 || document.callbacks.len() > questpc7_reward_bounds::PER_DOCUMENT {
            return Err(format!("{name}: callback schema or bounds"));
        }
        count = count.saturating_add(document.callbacks.len());
        if !questpc7_reward_bounds::within_registered_total(count, sources) {
            return Err(format!("{name}: registered callback bounds"));
        }
        keys.extend(document.callbacks.into_iter().map(|c| c.npc));
    }
    Ok(keys)
}

fn reward_callback_npcs() -> Result<&'static std::collections::BTreeSet<String>, &'static str> {
    static NPCS: std::sync::OnceLock<Result<std::collections::BTreeSet<String>, String>> =
        std::sync::OnceLock::new();
    NPCS.get_or_init(|| load_reward_callback_npcs(R4_NPC_CALLBACKS))
        .as_ref()
        .map_err(String::as_str)
}

fn reward_callback_npc(key: &str) -> bool {
    reward_callback_npcs().is_ok_and(|npcs| npcs.contains(key))
}

/// The listed documents in order, then the entry documents by file name.
fn with_entries<'a>(listed: &'a [&'a str], entries: &'a [(&'a str, &'a str)]) -> Vec<&'a str> {
    listed
        .iter()
        .copied()
        .chain(entries.iter().map(|(_, text)| *text))
        .collect()
}

// Closed World-change native NPC consumers, never a general Dialogue fallback.
// Crystal 9f5a72c: benevola.lua cdc852e9..:176-180; orockle.lua
// d2c5d365..:77-83 (six canonical offers, no greeting override).
// Shared default handler 8479e2aa..:81-82,92 supplies Orockle's text.
const YEO_GREET: &str = "Ah, it's you. Nice to see you.";
const BENE_GREET: &str = "Greetings. I hope you are here on a {mission} for nature!";
const OROCKLE: &str = "oteryn:npc.orockle";
const DEEP_SEAS_GUARDIAN: &str = "oteryn:npc.guardian_of_the_deep_seas";
const OROCKLE_FAREWELL: &str = "Good bye, |PLAYERNAME|.";
const OROCKLE_TRADE: &str = "Of course, just browse through my wares.";
const SHARED_WORLD_NPC_SOURCE: &str = "cdc852e9469d0afe12f4f15294f4f22659454359b5da667358b4e5a4c3115422:176-180;d2c5d365f1478af39aefe90776226f016ddd6f2fb595c94d38e0a557ae148b8d:77-83;75ad4f7af508e8ab40004b3413ff831e331072c605d1d2ba29dc303dc29dfdc5:26-60;8479e2aa7904915ef23bcbc50eef3ac9c9a8b2588cc16dc8713f33fa0cfec35a:81-82,92;wiki:69583@1149608:4e4593cc7f581654f984a86a66309f349dfb23f19a38adf9856c625a8522c0eb:158;yeo-retained-canonical-greeting-v1";

const YASIR: &str = "oteryn:npc.yasir";
const MORDECAI: &str = "oteryn:npc.mordecai";
// Retained Crystal 9f5a72c: npc/yasir.lua d189aab0.. L812-833 and
// npc_system/npc_handler.lua 8479e2aa.. L79-81 (unoverridden default greet).
// The ariki handler opens the shop silently; the dispatch open grants Si, Ariki!.
const YASIR_GREET: &str = "Greetings, |PLAYERNAME|.";
const YASIR_FAREWELL: &str = "Si, jema ze harun. <waves>";
const YASIR_JOB: &str = "Tje hari ku ne finjala. {Ariki}?";
const YASIR_NAME: &str = "Me Yasir.";
const YASIR_PASSAGE: &str = "Soso yana. <shakes his head>";
const YASIR_SOURCE: &str = "d189aab0cdedb7f00bec2977c92e116240a9ca029569f537d9b24afcefb3f8a3:812-833;8479e2aa7904915ef23bcbc50eef3ac9c9a8b2588cc16dc8713f33fa0cfec35a:79-81";

fn yasir_keywords() -> Vec<crate::content::ProjectV2DialogueKeyword> {
    [
        ("name", YASIR_NAME),
        ("job", YASIR_JOB),
        ("passage", YASIR_PASSAGE),
    ]
    .into_iter()
    .map(|(key, reply)| crate::content::ProjectV2DialogueKeyword {
        key: key.into(),
        triggers: vec![key.into()],
        reply: vec![reply.into()],
        fallback: false,
        links: Vec::new(),
        only_focus: true,
        only_unfocus: false,
        reset: false,
        ungreet: false,
        move_up: None,
        children: Vec::new(),
    })
    .collect()
}

/// Every trigger phrase must match as whole words. Separate phrases can occur in any order.
fn dialogue_triggers_match(said: &[String], triggers: &[String]) -> bool {
    !triggers.is_empty()
        && triggers
            .iter()
            .all(|trigger| contains_words(said, &words(trigger)))
}

fn literal_keyword(keyword: &crate::content::ProjectV2DialogueKeyword) -> bool {
    keyword.reply.len() == 1
        && keyword.children.is_empty()
        && !keyword.fallback
        && !keyword.only_unfocus
        && !keyword.reset
        && !keyword.ungreet
        && keyword.move_up.is_none()
        && keyword.links.is_empty()
}

/// A Crystal travel child and its effects on the current conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TravelDecline {
    pub reply: Vec<String>,
    pub ungreet: bool,
    pub reset_topic: bool,
    fallback: bool,
}

/// What one NPC says, from its generated catalogue replies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcTalkEntry {
    pub name: String,
    bank: bool,
    admitted_dialogue: bool,
    dialogue_keywords: Vec<crate::content::ProjectV2DialogueKeyword>,
    source_keyword_count: usize,
    greetings: Vec<String>,
    farewells: Vec<String>,
    greeting_reply: String,
    greeting_continuation: Vec<String>,
    farewell_reply: String,
    focus_greet: Option<source_dialogue::FocusReply>,
    focus_farewell: Option<source_dialogue::FocusReply>,
    source_name_templates: bool,
    source_walkaway: Option<String>,
    send_trade: Vec<String>,
    /// The service lines, joined; `None` when the NPC has no service.
    topic_reply: Option<String>,
    /// The admitted offers of every Service of the NPC, in source order (NPC-CMD-1b).
    offers: Vec<ProjectV2ServiceOffer>,
    travel_declines: HashMap<String, TravelDecline>,
    pub travel_routes: Vec<crate::content::npc_catalogue::travel::TravelRoute>,
    pub premium_services: Vec<crate::content::npc_catalogue::premium_services::PremiumNpcService>,
}

impl NpcTalkEntry {
    pub fn bank(&self) -> bool {
        self.bank
    }

    /// A pending route's matching decline. An exact destination such as Venore
    /// can replace a quote even when it contains the Crystal decline substring.
    pub fn travel_decline(&self, route: &str, lowercase: &str) -> Option<&TravelDecline> {
        self.travel_declines.get(route).filter(|decline| {
            if decline.fallback {
                !lowercase.contains("yes")
            } else {
                lowercase.contains("no")
                    && !self
                        .travel_routes
                        .iter()
                        .any(|route| route.matches_keyword(lowercase))
            }
        })
    }

    /// The admitted offers the trade window projects.
    pub fn offers(&self) -> &[ProjectV2ServiceOffer] {
        &self.offers
    }

    /// The authored messages sent when the shop window opens.
    pub fn send_trade(&self) -> &[String] {
        &self.send_trade
    }

    /// Whether the message contains a greeting authored for this NPC.
    pub fn matches_greeting(&self, text: &str) -> bool {
        matches_greeting(&words(text), &self.greetings)
    }

    /// Whether a focus message or an admitted dialogue keyword takes precedence over a default callback.
    pub fn matches_focus_or_dialogue(&self, text: &str) -> bool {
        let said = words(text);
        matches_greeting(&said, &self.greetings)
            || self.is_farewell(&said)
            || focus_reply(self.focus_greet.as_ref(), &said, false).is_some()
            || focus_reply(self.focus_farewell.as_ref(), &said, false).is_some()
            || says_any(&said, &TRADE_WORDS)
            || self.dialogue_keyword(text, &said, false).is_some()
    }

    /// Whether the focused NPC's authored dialogue consumes the message before its shop: an
    /// authored keyword that is not itself `npc_key`'s trade request (`news trade`, not Yasir's
    /// `trade` or `ariki` keywords, which reply and open the window).
    pub fn dialogue_keyword_preempts_trade(&self, npc_key: &str, text: &str) -> bool {
        let said = words(text);
        let lower = text.to_ascii_lowercase();
        self.dialogue_keywords
            .iter()
            .enumerate()
            .any(|(index, keyword)| {
                let trigger: Vec<_> = keyword
                    .triggers
                    .iter()
                    .flat_map(|part| words(part))
                    .collect();
                self.keyword_matches(index, &lower, &said, &keyword.triggers)
                    && !asks_to_trade_for(npc_key, &trigger.join(" "))
            })
    }

    fn is_farewell(&self, said: &[String]) -> bool {
        self.farewells
            .iter()
            .any(|word| contains_words(said, &words(word)))
    }

    fn keyword_matches(
        &self,
        index: usize,
        lower: &str,
        said: &[String],
        triggers: &[String],
    ) -> bool {
        if index >= self.source_keyword_count {
            return dialogue_triggers_match(said, triggers);
        }
        // Crystal compares the first position of each trigger in the full utterance.
        let mut previous = 0;
        !triggers.is_empty()
            && triggers.iter().all(|trigger| {
                let Some(found) = lower.find(trigger.as_str()) else {
                    return false;
                };
                let ordered = found >= previous;
                previous = found;
                ordered
            })
    }

    fn dialogue_keyword(
        &self,
        text: &str,
        said: &[String],
        require_whole_words: bool,
    ) -> Option<&crate::content::ProjectV2DialogueKeyword> {
        let lower = text.to_ascii_lowercase();
        self.dialogue_keywords
            .iter()
            .enumerate()
            .find(|(index, keyword)| {
                self.keyword_matches(*index, &lower, said, &keyword.triggers)
                    && (!require_whole_words || dialogue_triggers_match(said, &keyword.triggers))
            })
            .map(|(_, keyword)| keyword)
    }

    /// The line that ends a conversation.
    pub fn farewell(&self) -> &str {
        &self.farewell_reply
    }

    /// Render a qualified source template once using the admitted customer name.
    pub fn render_source_text(&self, text: &str, player_name: &str) -> String {
        if self.source_name_templates {
            crate::quest_greetings::render_player_name(text, player_name)
        } else {
            text.to_owned()
        }
    }

    pub fn walkaway(&self) -> &str {
        self.source_walkaway.as_deref().unwrap_or(self.farewell())
    }

    pub fn walkaway_for(&self, player_name: &str) -> String {
        self.render_source_text(self.walkaway(), player_name)
    }

    #[doc(hidden)]
    pub fn new(name: &str, topic: Option<&str>) -> Self {
        Self {
            name: name.to_owned(),
            bank: false,
            admitted_dialogue: false,
            dialogue_keywords: Vec::new(),
            source_keyword_count: 0,
            greetings: GREETINGS.iter().map(|word| (*word).to_owned()).collect(),
            farewells: FAREWELLS.iter().map(|word| (*word).to_owned()).collect(),
            greeting_continuation: Vec::new(),
            greeting_reply: format!("Greetings, I am {name}."),
            farewell_reply: "Farewell.".to_owned(),
            focus_greet: None,
            focus_farewell: None,
            source_name_templates: false,
            source_walkaway: None,
            send_trade: Vec::new(),
            topic_reply: topic.map(str::to_owned),
            offers: Vec::new(),
            premium_services: Vec::new(),
            travel_declines: HashMap::new(),
            travel_routes: Vec::new(),
        }
    }

    /// Source greeting for an explicit conversation test fixture.
    #[doc(hidden)]
    pub fn with_source_greeting(mut self, greeting: &str) -> Self {
        self.greeting_reply = greeting.into();
        self.source_name_templates = true;
        self
    }

    #[doc(hidden)]
    pub fn with_bank(mut self) -> Self {
        self.bank = true;
        self
    }

    #[doc(hidden)]
    pub fn with_offers(mut self, offers: Vec<ProjectV2ServiceOffer>) -> Self {
        self.offers = offers;
        self
    }
}

/// Catalogue display names and the qualified native talk entries, by NPC key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcTalkBook {
    /// Source-qualified automatic speech, installed only by the catalogue/bundle boot binding.
    source_voices: std::collections::BTreeMap<String, crate::npc_voice::VoiceProfile>,
    source_walks: Option<crate::npc_actor::NpcWalkBook>,
    /// S-ENTNAME: all admitted catalogue names, including NPCs without native dialogue.
    display_names: HashMap<String, String>,
    npcs: HashMap<String, NpcTalkEntry>,
    /// The revision the trade windows carry: derived from the catalogue's source tree digest, so
    /// it changes exactly when the content the offers come from changes. Never 0.
    catalogue_revision: u64,
    mean_buy_prices: HashMap<(String, String), u64>,
    lowest_sell_prices: HashMap<(String, String), u64>,
}

fn mean_buy_prices(model: &NpcServiceModel) -> HashMap<(String, String), u64> {
    use crate::content::ProjectV2ServiceOfferDirection::BuyFromPlayer;
    let mut sums = HashMap::<_, (u128, u128)>::new();
    for service in model.services().values() {
        for offer in &service.offers {
            if offer.direction != BuyFromPlayer || offer.unit_price == 0 {
                continue;
            }
            let (sum, samples) = sums
                .entry((&offer.item.key, &offer.item.revision))
                .or_default();
            // Admitted multi-unit rows are stackable. Charged/fluid rows
            // admitted by the service model already quote a single item.
            *sum += u128::from(offer.unit_price / u64::from(offer.count.unwrap_or(1)));
            *samples += 1;
        }
    }
    sums.into_iter()
        .filter_map(|((key, revision), (sum, samples))| {
            u64::try_from(sum / samples)
                .ok()
                .filter(|price| *price > 0)
                .map(|price| ((key.clone(), revision.clone()), price))
        })
        .collect()
}

// Crystal 201189f8 NPC scripts with literal or default focus and ordinary shop handling.
const LITERAL_SHOP_FOCUS: &[&str] = &[
    "oteryn:npc.alexander",
    "oteryn:npc.arito",
    "oteryn:npc.ashtamor",
    "oteryn:npc.asima",
    "oteryn:npc.augustin",
    "oteryn:npc.aurelia",
    "oteryn:npc.avriel",
    "oteryn:npc.battlemart",
    "oteryn:npc.beatrice",
    "oteryn:npc.bertha",
    "oteryn:npc.billy",
    "oteryn:npc.carlos",
    "oteryn:npc.dal_the_huntress_day",
    "oteryn:npc.dal_the_huntress_night",
    "oteryn:npc.dixi",
    "oteryn:npc.eddy",
    "oteryn:npc.edvard",
    "oteryn:npc.feizuhl",
    "oteryn:npc.fiona",
    "oteryn:npc.fral_the_butcher_day",
    "oteryn:npc.fral_the_butcher_night",
    "oteryn:npc.frodo",
    "oteryn:npc.galuna",
    "oteryn:npc.hamish",
    "oteryn:npc.harog",
    "oteryn:npc.hyacinth",
    "oteryn:npc.iwan",
    "oteryn:npc.jakahr",
    "oteryn:npc.jehan_the_baker_day",
    "oteryn:npc.jehan_the_baker_night",
    "oteryn:npc.jezzara",
    "oteryn:npc.lailene",
    "oteryn:npc.leonora",
    "oteryn:npc.lily",
    "oteryn:npc.luna",
    "oteryn:npc.mehkesh",
    "oteryn:npc.memech",
    "oteryn:npc.mirabell",
    MORDECAI,
    "oteryn:npc.obi",
    "oteryn:npc.onfroi_night",
    "oteryn:npc.perod",
    "oteryn:npc.quero",
    "oteryn:npc.red_lilly",
    "oteryn:npc.richard",
    "oteryn:npc.rudolph",
    "oteryn:npc.scott",
    "oteryn:npc.sinatuki",
    "oteryn:npc.talila",
    "oteryn:npc.timur",
    "oteryn:npc.the_lootmonger",
    "oteryn:npc.tokel",
    "oteryn:npc.vera",
    "oteryn:npc.wes_the_blacksmith_day",
    "oteryn:npc.wes_the_blacksmith_night",
    "oteryn:npc.willie",
    "oteryn:npc.yoem",
    "oteryn:npc.zethra",
    "oteryn:npc.zora",
];

impl NpcTalkBook {
    /// The boot binding. It also refuses a book built while an embedded Quest contact or
    /// greeting document was invalid, because the constructors then admit none of them.
    pub fn bind_source_voices(
        &mut self,
        catalogue: &crate::content::NpcDataCatalogue,
        model: &NpcServiceModel,
        qualify: impl Fn(&str) -> Option<String>,
    ) -> Result<(), crate::npc_voice::VoiceError> {
        let documents = reward_greetings().and(reward_callback_npcs()).map(|_| ());
        self.bind_with_documents(documents, catalogue, model, qualify)
    }

    fn bind_with_documents(
        &mut self,
        documents: Result<(), &'static str>,
        catalogue: &crate::content::NpcDataCatalogue,
        model: &NpcServiceModel,
        qualify: impl Fn(&str) -> Option<String>,
    ) -> Result<(), crate::npc_voice::VoiceError> {
        documents.map_err(crate::npc_voice::VoiceError::QuestDocument)?;
        if self.catalogue_revision != Self::from_model(model).catalogue_revision {
            return Err(crate::npc_voice::VoiceError::ContentSourceMismatch);
        }
        let walks = crate::npc_actor::NpcWalkBook::from_catalogue(catalogue, model)
            .map_err(|_| crate::npc_voice::VoiceError::ContentSourceMismatch)?;
        self.source_voices = crate::npc_voice::profiles_from_catalogue(catalogue, model, qualify)?;
        self.source_walks = Some(walks);
        Ok(())
    }

    pub fn mean_buy_price(&self, key: &str, revision: &str) -> Option<u64> {
        self.mean_buy_prices
            .get(&(key.to_owned(), revision.to_owned()))
            .copied()
    }

    pub fn source_walks(&self) -> Option<&crate::npc_actor::NpcWalkBook> {
        self.source_walks.as_ref()
    }

    pub fn source_voices(
        &self,
    ) -> &std::collections::BTreeMap<String, crate::npc_voice::VoiceProfile> {
        &self.source_voices
    }

    /// Entries for generated replies, authored merchants and explicitly supported dialogues.
    pub fn from_model(model: &NpcServiceModel) -> Self {
        Self::from_model_with_native_quests(model, &[])
    }

    /// Admit only the caller's native quest NPCs' existing literal greetings.
    /// Stateful keywords and durable writes remain with the native dispatcher.
    pub fn from_model_with_native_quests(model: &NpcServiceModel, native_npcs: &[&str]) -> Self {
        Self::from_model_with_sources(
            model,
            native_npcs,
            world_change_journals::SOURCE,
            reward_greetings().unwrap_or_default(),
        )
    }

    #[cfg(test)]
    fn from_model_with_journal_source(
        model: &NpcServiceModel,
        native_npcs: &[&str],
        source: &str,
    ) -> Self {
        Self::from_model_with_sources(
            model,
            native_npcs,
            source,
            reward_greetings().unwrap_or_default(),
        )
    }

    fn from_model_with_sources(
        model: &NpcServiceModel,
        native_npcs: &[&str],
        source: &str,
        greetings: &[RewardMessages],
    ) -> Self {
        // Chip buys wood at the Fields of Glory clearing (TibiaWiki 76247, rev 893906).
        // Stan's February prices are from Dia das Máscaras, rev 419853.
        const EVENT_TRADE: &str = include_str!("../../../../content/npcs/event-trade.json");
        // Malformed authored offers admit no event trade, as for the journal keys below.
        let event_offers: HashMap<String, Vec<ProjectV2ServiceOffer>> =
            serde_json::from_str(EVENT_TRADE).unwrap_or_default();
        let journal_npcs = world_change_journals::npc_keys(source).unwrap_or_default();
        let mut book = Self {
            catalogue_revision: revision_of(&format!(
                "npc-trade-3:v3|npc-marriage-1|oriental-trader-v1|al-dee-exchange-v1|uzgod-knife-v1|seymour-present-v1|sinatuki-fish-v1|c16-shops-v1|valentina-focus-v1\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}",
                crate::content::npc_catalogue::quest_access::book_digest(
                    &crate::content::npc_catalogue::quest_shops::book_digest(
                        &crate::content::npc_catalogue::grizzly_shop::book_digest(
                            model.source_tree_digest()
                        )
                    )
                ),
                format_args!(
                    "{}\0{}\0{}\0{}\0{}",
                    dark_trails::TEXT,
                    format_args!("{}\0{}", SHARED_WORLD_NPC_SOURCE, YEO_GREET),
                    BENE_GREET,
                    OROCKLE_FAREWELL,
                    OROCKLE_TRADE
                ),
                isle_of_evil::revision_material(),
                format_args!(
                    "{}\0{}",
                    with_entries(REWARD_CALLBACKS, R4_NPC_CALLBACKS).join("\0"),
                    source
                ),
                with_entries(REWARD_GREETINGS, R4_DIALOGUES_QUESTS).join("\0"),
                crate::content::npc_catalogue::healing::DATA,
                format_args!(
                    "{}\0{}\0{}",
                    crate::content::npc_catalogue::travel::revision_material(),
                    crate::content::npc_catalogue::travel::CRYSTAL_HELPERS,
                    crate::content::npc_catalogue::travel::NIMMERSATT_PASSAGE,
                ),
                YASIR_SOURCE,
                YASIR_GREET,
                YASIR_FAREWELL,
                YASIR_JOB,
                YASIR_NAME,
                YASIR_PASSAGE,
                format_args!(
                    "{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}",
                    literal_contacts::REVISION_MATERIAL,
                    source_dialogue::SOURCE,
                    source_dialogue::TRAVEL_DECLINES,
                    literal_contacts::REGIONAL_SOURCE,
                    regional_contacts::DATA,
                    crate::content::npc_catalogue::subtype_trades::REGIONAL_DATA,
                    EVENT_TRADE,
                    LITERAL_SHOP_FOCUS.join("\0"),
                ),
            )),
            ..Self::default()
        };
        book.mean_buy_prices = mean_buy_prices(model);
        book.lowest_sell_prices = sell_prices::lowest_sell_prices(model);
        for (reference, npc) in model.npcs() {
            book.display_names
                .insert(reference.key.clone(), npc.name.clone());
            let source_dialogue = source_dialogue::catalogue().get(&reference.key);
            let dark_messages = dark_trails::messages(&reference.key);
            let isle_messages = isle_of_evil::messages(&reference.key);
            let reward_messages = admitted_messages(greetings, &reference.key, native_npcs);
            let stag = matches!(
                reference.key.as_str(),
                "oteryn:npc.captain_marie_denise_banner"
                    | "oteryn:npc.eldoran_the_ambitious"
                    | "oteryn:npc.guard_captain_hartford"
                    | "oteryn:npc.kesar_the_younger_day"
                    | "oteryn:npc.lieutenant_harlan"
                    | "oteryn:npc.second_in_command_demeron"
            );
            let native_quest = stag || native_npcs.contains(&reference.key.as_str());
            if !caller_scope::allows(&reference.key, native_quest) {
                continue;
            }
            let rune_shop = !native_quest
                && matches!(
                    reference.key.as_str(),
                    "oteryn:npc.alexander"
                        | "oteryn:npc.asima"
                        | "oteryn:npc.aurelia"
                        | "oteryn:npc.chartan"
                        | "oteryn:npc.fenech"
                        | "oteryn:npc.frederik"
                        | "oteryn:npc.ghorza"
                        | "oteryn:npc.gnomegica"
                        | "oteryn:npc.nelly"
                        | "oteryn:npc.tandros"
                        | "oteryn:npc.topsy"
                        | "oteryn:npc.xodet"
                );
            let premium_services = crate::content::npc_catalogue::premium_services::resolve(
                &reference.key,
                &npc.services,
            );
            let rotem_valos = reference.key == crate::content::npc_catalogue::rotem_valos::NPC;
            // The paid-travel owner checks these quest gates against locked
            // durable progress at quote and commit, independently of NPC scripts.
            let travel_routes = crate::content::npc_catalogue::travel::resolve(
                model,
                &reference.key,
                &npc.services,
            )
            .into_iter()
            .filter(|route| {
                // These quest-specific conversations still need their native
                // executor. Ordinary ferries retain the paid owner's gate checks.
                native_quest
                    || !matches!(
                        reference.key.as_str(),
                        "oteryn:npc.dalbrect" | "oteryn:npc.rapanaio_boat"
                    )
                    || (route.quest_gate.is_none() && route.route.required_quest_tracks.is_empty())
            })
            .collect::<Vec<_>>();
            let travel_declines = travel_routes
                .iter()
                .filter_map(|route| {
                    let key = &route.route.key;
                    let decline = if let Some(source) =
                        source_dialogue::travel_decline(&reference.key, key)
                    {
                        source
                    } else {
                        let child = npc.bank_dialogue
                            .as_ref()?
                            .keywords
                            .iter()
                            .filter(|keyword| {
                                keyword.key == *key
                                    || matches!(keyword.triggers.as_slice(), [word] if route.matches_keyword(word))
                            })
                            .find_map(|keyword| {
                                keyword
                                    .children
                                    .iter()
                                    .find(|child| child.triggers == ["no"])
                                    .or_else(|| keyword.children.iter().find(|child| child.fallback))
                            })?;
                        TravelDecline {
                            reply: child.reply.clone(),
                            ungreet: child.ungreet,
                            reset_topic: false,
                            fallback: child.fallback,
                        }
                    };
                    Some((key.clone(), decline))
                })
                .collect();
            let bank = npc
                .services
                .iter()
                .filter_map(|reference| model.services().get(reference))
                .any(|service| service.bank);
            let regional_dialogue = npc
                .bank_dialogue
                .as_ref()
                .filter(|_| literal_contacts::regional(&reference.key));
            let regional = regional_contacts::get(&reference.key);
            let regional_keywords = || {
                regional_dialogue
                    .into_iter()
                    .flat_map(|dialogue| &dialogue.keywords)
                    .filter(|keyword| {
                        literal_keyword(keyword) && !keyword.reply[0].contains("|TIME|")
                    })
            };
            let mut merged_regional_keywords = false;
            let valentina = reference.key == "oteryn:npc.valentina";
            let literal_shop_focus = LITERAL_SHOP_FOCUS.contains(&reference.key.as_str());
            let mut journal_fallback = false;
            let mut merchant_dialogue = None;
            let mut regional_source = false;
            let mut regional_walkaway = None;
            let messages = if native_quest
                && matches!(
                    reference.key.as_str(),
                    "oteryn:npc.strange_pipe"
                        | "oteryn:npc.strange_pipe_1"
                        | "oteryn:npc.strange_pipe_2"
                        | "oteryn:npc.strange_pipe_3"
                ) {
                // Crystal201189f: each pipe's unconditional storage callback
                // inherits these NpcHandler messages; it declares no override.
                // The native dispatcher still commits the access write first.
                (
                    "Greetings, |PLAYERNAME|.".into(),
                    "Good bye, |PLAYERNAME|.".into(),
                    None,
                    Vec::new(),
                )
            } else if reference.key == "oteryn:npc.grizzly_adams" {
                // W15c: the existing NPC owner opens the conversation; confirmed task
                // choices and their stateful replies belong to native Grizzly dispatch.
                (
                    "Welcome to the Paw and Fur - Hunting Elite. Would you like to join?".into(),
                    "Good hunting!".into(),
                    Some("Ask me about tasks, points, rank, promotion or bosses.".into()),
                    Vec::new(),
                )
            } else if reference.key == "oteryn:npc.lynda" {
                // Crystal201189f lynda.lua:307-309; only the native marriage caller opens.
                (
                    "Welcome in the name of the gods, pilgrim |PLAYERNAME|!".into(),
                    "Be careful on your journeys.".into(),
                    Some(
                        "Ask me about marriage, celebration, removing a proposal, or divorce."
                            .into(),
                    ),
                    Vec::new(),
                )
            } else if reference.key == DEEP_SEAS_GUARDIAN {
                // Retained Crystal Guardian is an NPC stub with FocusModule and no overrides
                // or shop. The same pinned default handler supplies greeting and farewell;
                // the native quest adapter owns its authored stateful mission conversation.
                (
                    YASIR_GREET.into(),
                    OROCKLE_FAREWELL.into(),
                    None,
                    Vec::new(),
                )
            } else if reference.key == "oteryn:npc.yeo" {
                // Retained canonical Yeo dialogue supplies these greeting/farewell lines.
                // Wiki supplies the ten-shrimp barter; native dispatch owns confirmation.
                (YEO_GREET.into(), "Mhm.".into(), None, Vec::new())
            } else if reference.key == "oteryn:npc.benevola" {
                (BENE_GREET.into(), "Good bye.".into(), None, Vec::new())
            } else if reference.key == OROCKLE {
                // Canonical catalogue offers remain the sole shop source; no mission mint.
                (
                    YASIR_GREET.into(),
                    OROCKLE_FAREWELL.into(),
                    Some(OROCKLE_TRADE.into()),
                    Vec::new(),
                )
            } else if reference.key == YASIR {
                // Closed native consumer: no other Dialogue-backed merchant is admitted.
                (
                    YASIR_GREET.into(),
                    YASIR_FAREWELL.into(),
                    Some(YASIR_JOB.into()),
                    yasir_keywords(),
                )
            } else if matches!(
                reference.key.as_str(),
                "oteryn:npc.ambassador_manop" | "oteryn:npc.enpa_deia_pema"
            ) {
                // MONKQUEST3: greeting belongs to the NPC owner; stateful pilgrimage
                // replies and all writes belong to the native quest caller in dispatch.
                (
                    format!(
                        "Harmony, friend. I am {}. Ask me about the pilgrimage.",
                        npc.name
                    ),
                    "May your path lead to enlightenment.".into(),
                    Some("Ask me about your pilgrimage or progress on the Three-Fold Path.".into()),
                    Vec::new(),
                )
            } else if matches!(
                reference.key.as_str(),
                "oteryn:npc.mayor_pocaro" | "oteryn:npc.wayland_smythers"
            ) && npc.services.is_empty()
            {
                // SUMMER: the model's historical `bank_dialogue` carrier holds the
                // admitted messages for every Dialogue-backed NPC. Only these Summer NPCs'
                // literal, single-line lore is qualified here. Quest callbacks and
                // multipart/stateful branches remain outside the talk consumer.
                let Some(dialogue) = &npc.bank_dialogue else {
                    continue;
                };
                if dialogue.greet.len() != 1 || dialogue.farewell.len() != 1 {
                    continue;
                }
                (
                    dialogue.greet[0].clone(),
                    dialogue.farewell[0].clone(),
                    None,
                    dialogue
                        .keywords
                        .iter()
                        .filter(|keyword| literal_keyword(keyword))
                        .cloned()
                        .collect(),
                )
            } else if let Some(greeting) = crate::quest_greetings::get(&reference.key)
                .filter(|_| reference.key != "oteryn:npc.spectulus")
            {
                // Only the closed source NPCs with native quest callers open here.
                // Their conditional topics and writes remain with dispatch.
                (
                    greeting.greet.text.clone(),
                    greeting.farewell.text.clone(),
                    None,
                    Vec::new(),
                )
            } else if let Some(greeting) = endgame_greeting(&reference.key) {
                // Only these source NPCs have native stateful Quest
                // consumers. This admits their greeting, not their Lua/script
                // branches; dispatch owns every confirmation and durable write.
                (greeting.into(), "Farewell.".into(), None, Vec::new())
            } else if let Some(messages) = reward_messages {
                // An authored focus message takes precedence over quest contact copy.
                // Dispatch still owns the stateful exchanges.
                let authored_greeting = npc.bank_dialogue.as_ref().and_then(|dialogue| {
                    match dialogue.greet.as_slice() {
                        [line] if !line.is_empty() => Some(line.as_str()),
                        _ => None,
                    }
                });
                let greet = match reference.key.as_str() {
                    LUBO => LUBO_GREET,
                    // TibiaWiki Oldrak transcript, revision 433053.
                    "oteryn:npc.oldrak" => {
                        "Welcome |PLAYERNAME|! Rarely I can welcome visitors in these days."
                    }
                    // TibiaWiki Briasol and Fandom The Travelling Trader Quest/Spoiler.
                    "oteryn:npc.briasol" => {
                        "Ashari, |PLAYERNAME| and welcome to the Jewel Store of Ab'Dendriel."
                    }
                    "oteryn:npc.snake_eye" => "Hi |PLAYERNAME|. Come in and have a drink.",
                    // Fandom The Thieves Guild Quest/Spoiler.
                    "oteryn:npc.carina" => {
                        "Welcome, |PLAYERNAME|. I'm looking forward to trade with you."
                    }
                    "oteryn:npc.dorian" => "Greetings, |PLAYERNAME|!",
                    "oteryn:npc.herbert" => "At last! The audience arrives!",
                    // TibiaWiki NPC transcripts, revisions 368606, 435671 and 352590.
                    "oteryn:npc.chantalle" => "Hello. What brings you here?",
                    "oteryn:npc.kazzan" => {
                        "Feel welcome in the lands of the children of the enlightened Daraman, |PLAYERNAME|."
                    }
                    "oteryn:npc.one_eyed_joe" => {
                        "Hello there. I'm sorry, I hardly noticed you. I'm a bit nervous. The spooky sounds down there, you know."
                    }
                    // Fandom Venore Daily Tasks Quest/Spoiler.
                    "oteryn:npc.norman_the_foreman" => {
                        "Hello friend. You lookin' for a {job}? I could use a hand here."
                    }
                    // Fandom The Djinn War faction quest spoilers.
                    "oteryn:npc.melchior" => {
                        "Greetings, |PLAYERNAME|. I do not see your face, but I can read a thousand things in your voice!"
                    }
                    "oteryn:npc.ubaid" => {
                        "What? You know the word, |PLAYERNAME|? All right then - I won't kill you. At least, not now."
                    }
                    "oteryn:npc.umar" => {
                        "Whoa? You know the word! Amazing, |PLAYERNAME|! ... I should go and tell Fa'hradin. ... Well. Why are you here anyway, |PLAYERNAME|?"
                    }
                    // Black Bert's everyday greeting is still unverified in Global.
                    "oteryn:npc.black_bert" => &messages.greet,
                    _ => authored_greeting.unwrap_or(&messages.greet),
                };
                let keywords = if reference.key == LUBO {
                    lubo_story_keywords()
                } else {
                    Vec::new()
                };
                (greet.into(), messages.farewell.clone(), None, keywords)
            } else if reference.key == "oteryn:npc.seymour" {
                // TIBIAWIKI_STRUCTURED: Present Quest/Spoiler, Seymour transcript.
                (
                    "Hello, |PLAYERNAME|. Welcome to the Academy of Rookgaard. May I sign you up as a student?".into(),
                    "Good bye, |PLAYERNAME|! And remember: No running up and down in the academy!".into(),
                    None,
                    Vec::new(),
                )
            } else if reference.key == "oteryn:npc.arito" {
                (
                    crate::quest_greetings::ARITO_GREETING.into(),
                    crate::quest_greetings::ARITO_FAREWELL.into(),
                    None,
                    Vec::new(),
                )
            } else if rune_shop || literal_shop_focus {
                // Use source focus messages and Crystal's handler defaults.
                // Only literal, single-line keywords are supported here.
                let Some(dialogue) = &npc.bank_dialogue else {
                    continue;
                };
                (
                    dialogue
                        .greet
                        .first()
                        .cloned()
                        .unwrap_or_else(|| regional_contacts::GREET.into()),
                    dialogue
                        .farewell
                        .first()
                        .cloned()
                        .unwrap_or_else(|| regional_contacts::FAREWELL.into()),
                    None,
                    dialogue
                        .keywords
                        .iter()
                        .filter(|keyword| literal_keyword(keyword))
                        .cloned()
                        .collect(),
                )
            } else if reference.key == "oteryn:npc.uzgod" {
                // Source Obsidian Knife transcript; the confirmed item exchange is native.
                (
                    "Hiho |PLAYERNAME|! Wanna weapon, eh?".into(),
                    "Guut bye. Coming back soon.".into(),
                    None,
                    Vec::new(),
                )
            } else if reference.key == "oteryn:npc.al_dee" {
                // npc-br snapshot, Al Dee revid420190. Stateful exchange belongs to dispatch.
                (
                    "Hello, hello, |PLAYERNAME|! Please come in, look, and buy!".into(),
                    "Bye, bye |PLAYERNAME|.".into(),
                    None,
                    Vec::new(),
                )
            } else if reference.key == "oteryn:npc.yasir" {
                // TIBIAWIKI_STRUCTURED: npc-br/2026-09-28 snapshot, Yasir
                // revid433385, npc_lines. Only his literal trade dialogue is
                // admitted here; dispatch grants Si, Ariki! when the window opens.
                let keywords = ["ariki", "trade"]
                    .into_iter()
                    .map(|word| crate::content::ProjectV2DialogueKeyword {
                        key: word.into(),
                        triggers: vec![word.into()],
                        reply: vec!["Si! Haneka ariki!".into()],
                        fallback: false,
                        links: Vec::new(),
                        only_focus: true,
                        only_unfocus: false,
                        reset: false,
                        ungreet: false,
                        move_up: None,
                        children: Vec::new(),
                    })
                    .collect();
                (
                    "Yasu me halaka. <greets you friendly>".into(),
                    "Si, jema ze harun. <waves>".into(),
                    None,
                    keywords,
                )
            } else if let Some(contact) = regional.filter(|_| !bank) {
                merged_regional_keywords = true;
                (
                    contact
                        .greet
                        .as_deref()
                        .unwrap_or(regional_contacts::GREET)
                        .into(),
                    contact
                        .farewell
                        .as_deref()
                        .unwrap_or(regional_contacts::FAREWELL)
                        .into(),
                    None,
                    contact.keywords.clone(),
                )
            } else if let Some(messages) = npc
                .bank_dialogue
                .as_ref()
                .and_then(|dialogue| literal_contacts::regional_messages(&reference.key, dialogue))
            {
                regional_source = true;
                merged_regional_keywords = !bank;
                regional_walkaway = messages.walkaway;
                let passage = (!travel_routes.is_empty())
                    .then(|| "Ask me for a passage to your destination.".into());
                (
                    messages.greet,
                    messages.farewell,
                    passage,
                    messages.keywords,
                )
            } else if valentina {
                // Crystal 201189f8 valentina.lua:80-85. Prices still come from the
                // ordinary trade Service in the native catalogue.
                let Some(dialogue) = &npc.bank_dialogue else {
                    continue;
                };
                let ([greet], [farewell]) =
                    (dialogue.greet.as_slice(), dialogue.farewell.as_slice())
                else {
                    continue;
                };
                (
                    greet.clone(),
                    farewell.clone(),
                    None,
                    dialogue
                        .keywords
                        .iter()
                        .filter(|keyword| keyword.key == "job" && literal_keyword(keyword))
                        .cloned()
                        .collect(),
                )
            } else if let Some(replies) = &npc.generated_replies {
                let mut lines: Vec<&str> = Vec::new();
                for (_, line) in &replies.services {
                    if !lines.contains(&line.text.as_str()) {
                        lines.push(&line.text);
                    }
                }
                (
                    replies.greeting.text.clone(),
                    replies.farewell.text.clone(),
                    (!lines.is_empty()).then(|| lines.join(" ")),
                    Vec::new(),
                )
            } else if !travel_routes.is_empty() && reference.key != "oteryn:npc.rascalio" {
                let mut greeting = format!("Greetings, I am {}.", npc.name);
                let mut farewell = "Farewell.".to_owned();
                if matches!(
                    reference.key.as_str(),
                    "oteryn:npc.arden_cole" | "oteryn:npc.mira_sedge"
                ) && let Some(dialogue) = &npc.bank_dialogue
                    && let ([greet], [bye]) =
                        (dialogue.greet.as_slice(), dialogue.farewell.as_slice())
                {
                    greeting.clone_from(greet);
                    farewell.clone_from(bye);
                }
                (
                    greeting,
                    farewell,
                    Some("Ask me for a passage to your destination.".into()),
                    Vec::new(),
                )
            } else if !premium_services.is_empty() && !rotem_valos {
                (
                    format!("Greetings, I am {}.", npc.name),
                    "Farewell.".into(),
                    Some("Ask me about promotion or a blessing.".into()),
                    Vec::new(),
                )
            } else if bank {
                // Only the Bank Dialogue's explicitly supported, authored message shape is
                // consumed. Missing/multipart/stateful dialogue stays held, never generated.
                let Some(dialogue) = &npc.bank_dialogue else {
                    continue;
                };
                if dialogue.greet.len() != 1
                    || dialogue.farewell.len() != 1
                    || dialogue
                        .keywords
                        .iter()
                        .any(|keyword| !literal_keyword(keyword))
                {
                    continue;
                }
                (
                    dialogue.greet[0].clone(),
                    dialogue.farewell[0].clone(),
                    None,
                    dialogue.keywords.clone(),
                )
            } else if literal_contacts::admitted(&reference.key) && npc.services.is_empty() {
                // The historical `bank_dialogue` carrier also holds these explicitly
                // qualified lore contacts. Per-contact topic scope and the literal
                // matcher keep quest callbacks and exchange topics outside this path.
                let Some(dialogue) = &npc.bank_dialogue else {
                    continue;
                };
                if dialogue.greet.len() != 1 || dialogue.farewell.len() != 1 {
                    continue;
                }
                (
                    literal_contacts::greeting(&reference.key)
                        .unwrap_or(&dialogue.greet[0])
                        .to_owned(),
                    dialogue.farewell[0].clone(),
                    None,
                    dialogue
                        .keywords
                        .iter()
                        .filter(|keyword| {
                            literal_contacts::keyword_allowed(&reference.key, keyword)
                        })
                        .cloned()
                        .collect(),
                )
            } else if crate::content::npc_catalogue::healing::profile(&reference.key).is_some() {
                (
                    format!(
                        "Greetings, I am {}. Ask me for healing if you are injured.",
                        npc.name
                    ),
                    "Farewell.".into(),
                    None,
                    Vec::new(),
                )
            } else if let Some((greet, farewell)) = &dark_messages {
                (greet.clone(), farewell.clone(), None, Vec::new())
            } else if let Some(messages) = &isle_messages {
                (
                    messages.greet.clone(),
                    messages.farewell.clone(),
                    None,
                    Vec::new(),
                )
            } else if native_quest && reference.key == "oteryn:npc.kevin" {
                (
                    YASIR_GREET.into(),
                    "Good bye, |PLAYERNAME|.".into(),
                    None,
                    Vec::new(),
                )
            } else if native_quest && npc.dialogue.is_some() {
                // Conditional native greeting rules own the text. An absent literal
                // greeting still admits focus so that their reply or dismissal runs.
                let greeting = npc
                    .bank_dialogue
                    .as_ref()
                    .and_then(|dialogue| dialogue.greet.first())
                    .cloned()
                    .unwrap_or_default();
                let farewell = npc
                    .bank_dialogue
                    .as_ref()
                    .and_then(|dialogue| dialogue.farewell.first())
                    .cloned()
                    .unwrap_or_else(|| "Farewell.".into());
                (greeting, farewell, None, Vec::new())
            } else if journal_npcs.contains(&reference.key) {
                // The authored personal programme owns subsequent choices. Use the
                // pinned default handler's focus text, never a generic value-bearing topic.
                journal_fallback = true;
                (
                    YASIR_GREET.into(),
                    "Good bye, |PLAYERNAME|.".into(),
                    None,
                    Vec::new(),
                )
            } else if let Some(dialogue) = regional_dialogue {
                let focus_line = |lines: &[String], default: &str| match lines {
                    [line] => line.clone(),
                    _ => default.into(),
                };
                (
                    focus_line(&dialogue.greet, "Greetings, |PLAYERNAME|."),
                    focus_line(&dialogue.farewell, "Good bye, |PLAYERNAME|."),
                    None,
                    regional_keywords().cloned().collect(),
                )
            } else if source_dialogue.is_some() {
                (
                    "Greetings, |PLAYERNAME|.".into(),
                    "Good bye, |PLAYERNAME|.".into(),
                    None,
                    Vec::new(),
                )
            } else {
                let Some(dialogue) = npc.bank_dialogue.as_ref().filter(|_| {
                    npc.services
                        .iter()
                        .filter_map(|reference| model.services().get(reference))
                        .any(|service| {
                            !service.offers.is_empty() || !service.held_offers.is_empty()
                        })
                }) else {
                    continue;
                };
                // Catalogue merchants can open focus and use their existing offers.
                // Stateful keywords still need their native callers.
                merchant_dialogue = Some(dialogue);
                (
                    dialogue.greet.first().cloned().unwrap_or_default(),
                    dialogue.farewell.first().cloned().unwrap_or_default(),
                    None,
                    Vec::new(),
                )
            };
            let (mut greeting_reply, mut farewell_reply, topic_reply, mut dialogue_keywords) =
                messages;
            if merged_regional_keywords
                && npc.generated_replies.is_none()
                && travel_routes.is_empty()
            {
                for keyword in regional_keywords() {
                    if !dialogue_keywords
                        .iter()
                        .any(|existing| existing.triggers == keyword.triggers)
                    {
                        dialogue_keywords.push(keyword.clone());
                    }
                }
            }
            let mut greeting_continuation = Vec::new();
            if let Some(source) = source_dialogue {
                // The dispatcher can replace a greeting using the player's native
                // quest state. Keep its existing fallback for native quest speakers.
                if !native_quest
                    && crate::quest_greetings::get(&reference.key).is_none()
                    && reward_messages.is_none()
                    && let Some((line, remaining)) =
                        source.greet.as_deref().and_then(<[_]>::split_first)
                {
                    greeting_reply.clone_from(line);
                    greeting_continuation = remaining.to_vec();
                }
                if let Some(line) = &source.farewell {
                    farewell_reply.clone_from(line);
                }
                // Source order determines precedence. Published non-overlapping
                // keywords retain their existing fallback behaviour.
                let mut keywords = source.keywords.clone();
                keywords.extend(dialogue_keywords.into_iter().filter(|keyword| {
                    !source
                        .keywords
                        .iter()
                        .any(|source| source.triggers == keyword.triggers)
                }));
                dialogue_keywords = keywords;
            }
            let mut offers: Vec<_> = npc
                .services
                .iter()
                .filter_map(|service| model.services().get(service))
                .flat_map(|service| &service.offers)
                .cloned()
                .collect();
            for offer in event_offers.get(&reference.key).into_iter().flatten() {
                if !offers.contains(offer) {
                    offers.push(offer.clone());
                }
            }
            offers.retain(|offer| !held_rune_shop_offer(&reference.key, offer));
            if rotem_valos {
                greeting_reply = literal_contacts::ROTEM_GREETING.into();
                literal_contacts::add_promotion_alias(&mut dialogue_keywords);
            }
            book.npcs.insert(
                reference.key.clone(),
                NpcTalkEntry {
                    name: npc.name.clone(),
                    admitted_dialogue: !journal_fallback
                        && !matches!(reference.key.as_str(), YASIR | OROCKLE)
                        && (npc.dialogue.is_some() || regional.is_some())
                        && (premium_services.is_empty() || rotem_valos)
                        // Rascalio keeps his literal topics beside the event passage.
                        && (travel_routes.is_empty() || reference.key == "oteryn:npc.rascalio"),
                    travel_declines,
                    travel_routes,
                    premium_services,
                    bank: npc
                        .services
                        .iter()
                        .filter_map(|reference| model.services().get(reference))
                        .any(|service| service.bank),
                    greetings: if reference.key == "oteryn:npc.blind_orc"
                        && merchant_dialogue.is_some()
                    {
                        Vec::new()
                    } else {
                        source_dialogue
                            .and_then(|source| source.greetings.clone())
                            .or_else(|| {
                                reward_messages
                                    .filter(|messages| !messages.greeting_words.is_empty())
                                    .map(|messages| messages.greeting_words.clone())
                            })
                            .unwrap_or_else(|| {
                                match reference.key.as_str() {
                                    "oteryn:npc.alesar" => {
                                        &["hi", "hello", "hail", "djanni'hah"][..]
                                    }
                                    "oteryn:npc.baa_leal"
                                    | "oteryn:npc.bo_ques"
                                    | "oteryn:npc.gabel"
                                    | "oteryn:npc.malor"
                                    | "oteryn:npc.ubaid"
                                    | "oteryn:npc.umar" => &["djanni'hah"][..],
                                    "oteryn:npc.maryza" => &["hi maryza"],
                                    "oteryn:npc.rata_mari" => &["piedpiper", "hi", "hello", "hail"],
                                    _ => &GREETINGS[..],
                                }
                                .iter()
                                .map(|word| (*word).to_owned())
                                .chain(
                                    regional
                                        .into_iter()
                                        .flat_map(|contact| contact.greet_aliases.iter().cloned()),
                                )
                                .collect()
                            })
                    },
                    farewells: source_dialogue
                        .and_then(|source| source.farewells.clone())
                        .unwrap_or_else(|| {
                            FAREWELLS.iter().map(|word| (*word).to_owned()).collect()
                        }),
                    greeting_reply,
                    greeting_continuation,
                    farewell_reply,
                    focus_greet: source_dialogue.and_then(|source| source.focus_greet.clone()),
                    focus_farewell: source_dialogue
                        .and_then(|source| source.focus_farewell.clone()),
                    source_name_templates: source_dialogue.is_some()
                        || bank
                        || regional_dialogue.is_some()
                        || regional.is_some()
                        || regional_source
                        || merchant_dialogue.is_some()
                        || literal_contacts::greeting(&reference.key).is_some()
                        || reference.key == "oteryn:npc.lynda"
                        || matches!(reference.key.as_str(), YASIR | OROCKLE | DEEP_SEAS_GUARDIAN)
                        || dark_messages.is_some()
                        || isle_messages.is_some()
                        || native_quest
                        || reward_callback_npc(&reference.key)
                        || rune_shop
                        || matches!(
                            reference.key.as_str(),
                            "oteryn:npc.al_dee" | "oteryn:npc.seymour" | "oteryn:npc.uzgod"
                        )
                        || literal_shop_focus
                        || quest_merchant::contains(&reference.key)
                        || native_npcs.contains(&reference.key.as_str())
                        || journal_fallback,
                    source_walkaway: if let Some(line) =
                        source_dialogue.and_then(|source| source.walkaway.clone())
                    {
                        Some(line)
                    } else if dark_messages.is_some() {
                        Some(dark_trails::WALKAWAY.into())
                    } else if rune_shop
                        || reference.key == MORDECAI
                        || valentina
                        || reference.key == "oteryn:npc.zella_fenwick"
                    {
                        npc.bank_dialogue
                            .as_ref()
                            .and_then(|dialogue| dialogue.walkaway.first().cloned())
                    } else {
                        regional_walkaway
                            // An authored merchant without a walkaway line closes silently.
                            .or_else(|| {
                                merchant_dialogue.map(|dialogue| {
                                    dialogue.walkaway.first().cloned().unwrap_or_default()
                                })
                            })
                            .or_else(|| isle_messages.map(|messages| messages.walkaway))
                            .or_else(|| reward_messages.map(|messages| messages.walkaway.clone()))
                            .or_else(|| {
                                regional_dialogue.map(|dialogue| {
                                    match dialogue.walkaway.as_slice() {
                                        [line] => line.clone(),
                                        _ => "Good bye.".into(),
                                    }
                                })
                            })
                            .or_else(|| {
                                regional.map(|contact| {
                                    contact
                                        .walkaway
                                        .as_deref()
                                        .unwrap_or(regional_contacts::WALKAWAY)
                                        .into()
                                })
                            })
                    },
                    send_trade: npc
                        .bank_dialogue
                        .as_ref()
                        .map_or_else(Vec::new, |dialogue| dialogue.send_trade.clone()),
                    topic_reply,
                    dialogue_keywords,
                    source_keyword_count: source_dialogue.map_or(0, |source| source.keywords.len()),
                    offers,
                },
            );
        }
        book
    }

    #[doc(hidden)]
    pub fn with(mut self, key: &str, entry: NpcTalkEntry) -> Self {
        self.npcs.insert(key.to_owned(), entry);
        self
    }

    /// Admitted trader entries from this pinned book.
    pub fn entries(&self) -> impl Iterator<Item = &NpcTalkEntry> {
        self.npcs.values()
    }

    pub fn get(&self, key: &str) -> Option<&NpcTalkEntry> {
        self.npcs.get(key)
    }

    /// The catalogue's display name, even when this NPC has no qualified native dialogue.
    pub fn display_name(&self, key: &str) -> Option<&str> {
        self.npcs
            .get(key)
            .map(|entry| entry.name.as_str())
            .or_else(|| self.display_names.get(key).map(String::as_str))
    }

    pub fn catalogue_revision(&self) -> u64 {
        self.catalogue_revision.max(1)
    }
}

fn held_rune_shop_offer(npc: &str, offer: &ProjectV2ServiceOffer) -> bool {
    // The retained Global Cyclopedia capture (items.jsonl:552,1441,2869)
    // identifies these donor rows as different items or sellers.
    offer.direction == crate::content::ProjectV2ServiceOfferDirection::SellToPlayer
        && matches!(
            (npc, offer.item.key.as_str()),
            ("oteryn:npc.aurelia", "oteryn:item.tibia.i3178")
                | (
                    "oteryn:npc.topsy" | "oteryn:npc.xodet",
                    "oteryn:item.tibia.i8084"
                )
        )
}

/// Source-qualified native finale speakers. A script-backed NPC outside this exact
/// set remains unavailable through the native conversation consumer.
fn endgame_greeting(key: &str) -> Option<&'static str> {
    Some(match key {
        // SRV6: exact final-report speaker; Crystal kesar_the_younger_day.lua:286.
        "oteryn:npc.kesar_the_younger_day" => {
            "Hail, traveller. What brings you here during these dire times under {siege}? The fair Bounac is suffering greatly."
        }
        // Retained current-Tibia source identifies this canonical NPC. Its final
        // sequence is native; unavailable intermediate story copy stays suppressed.
        "oteryn:npc.planestrider_npc" => "Planestrider",
        // data-global/npc/flickering_soul.lua:198.
        "oteryn:npc.flickering_soul" => "Be greeted, living soul!",
        // data-global/npc/torkada.lua:96.
        "oteryn:npc.torkada" => "Greetings! This isn't the {time} to chitchat though.",
        // data-global/npc/bloodshade_rotten.lua:148.
        "oteryn:npc.bloodshade_rotten" => {
            "Mortal! If you are on a {quest} to serve the blood god, my master - be greeted! I can also cleanse you from rotten {taints} that burden your soul."
        }
        // data-global/npc/bloodshade_sacrifice.lua:93.
        "oteryn:npc.bloodshade_sacrifice" => {
            "Mortal! If you are on a {quest} to serve the blood god, my master - be greeted!"
        }
        _ => return None,
    })
}

/// FNV-1a over the digest text; 1 in place of 0.
fn revision_of(digest: &str) -> u64 {
    let hash = digest
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    hash.max(1)
}

/// An NPC the speaker could talk to: where it stands and what it says.
pub struct TalkNpc<'a, K> {
    pub id: K,
    pub position: ChatPosition,
    pub entry: &'a NpcTalkEntry,
}

/// The NPC's reply to a `say`: the NPC that answers and its text.
pub struct NpcReply<K> {
    pub id: K,
    pub text: String,
    pub continuation: Vec<String>,
}

impl<K> NpcReply<K> {
    pub fn into_lines(self) -> impl Iterator<Item = String> {
        std::iter::once(self.text)
            .chain(self.continuation)
            .filter(|line| !line.is_empty())
    }
}

/// Words that open the trade window (Canary modules.lua `FOCUS_TRADE_MESSAGE`).
const TRADE_WORDS: [&str; 2] = ["trade", "offers"];

/// Whether `text` asks the NPC to trade: the topic that opens the trade window.
pub fn asks_to_trade(text: &str) -> bool {
    says_any(&words(text), &TRADE_WORDS)
}

/// Source-specific shop keyword; ordinary merchants retain the standard trade words.
pub fn asks_to_trade_for(npc_key: &str, text: &str) -> bool {
    let source_keyword = match npc_key {
        YASIR => "ariki",
        crate::content::npc_catalogue::quest_shops::ALBINIUS => "buy",
        _ => return asks_to_trade(text),
    };
    let said = words(text);
    says_any(&said, &TRADE_WORDS) || says_any(&said, &[source_keyword])
}

fn says_any(said: &[String], list: &[&str]) -> bool {
    list.iter()
        .any(|word| contains_words(said, &[(*word).to_owned()]))
}

/// Applies `text`, said at `speaker`, to the NPC conversation `engaged`.
///
/// A conversation ends when its NPC is gone or out of range. While it runs, a farewell ends it
/// and a topic is answered; otherwise a greeting within range starts one (the nearest NPC, then
/// the lowest index in `npcs`).
pub fn talk<K: Copy + PartialEq>(
    speaker: ChatPosition,
    text: &str,
    npcs: &[TalkNpc<'_, K>],
    engaged: &mut Option<K>,
) -> Option<NpcReply<K>> {
    talk_with_speaker(speaker, text, npcs, engaged, false)
}

/// Applies the same conversation rules with the admitted speaker's creation sex.
pub fn talk_with_speaker<K: Copy + PartialEq>(
    speaker: ChatPosition,
    text: &str,
    npcs: &[TalkNpc<'_, K>],
    engaged: &mut Option<K>,
    female: bool,
) -> Option<NpcReply<K>> {
    let said = words(text);
    if let Some(current) = *engaged {
        let here = npcs.iter().find(|npc| {
            npc.id == current
                && speaker
                    .distance(npc.position)
                    .is_some_and(|d| d <= DEFAULT_TALK_RANGE)
        });
        let Some(npc) = here else {
            *engaged = None;
            return start(speaker, text, &said, npcs, engaged, female);
        };
        let generic_farewell = npc.entry.is_farewell(&said);
        // Require a whole-word topic when the message also matches a generic farewell.
        let keyword = npc.entry.dialogue_keyword(text, &said, generic_farewell);
        let farewell = focus_reply(npc.entry.focus_farewell.as_ref(), &said, female)
            .or_else(|| (generic_farewell && keyword.is_none()).then_some(npc.entry.farewell()));
        if let Some(farewell) = farewell {
            *engaged = None;
            return Some(NpcReply {
                id: npc.id,
                text: farewell.to_owned(),
                continuation: Vec::new(),
            });
        }
        if let Some(keyword) = keyword {
            return Some(NpcReply {
                id: npc.id,
                text: keyword.reply[0].clone(),
                continuation: keyword.reply[1..].to_vec(),
            });
        }
        if says_any(&said, &TOPICS) && !npc.entry.admitted_dialogue {
            let line =
                npc.entry.topic_reply.clone().unwrap_or_else(|| {
                    format!("{} has nothing to offer right now.", npc.entry.name)
                });
            return Some(NpcReply {
                id: npc.id,
                text: line,
                continuation: Vec::new(),
            });
        }
        // NPC-REGREET-1 (Canary npc_handler.lua `greet`): the NPC already talking to the speaker
        // does not greet it again; a greeting that reaches another NPC still starts there.
        return start(speaker, text, &said, npcs, engaged, female)
            .filter(|reply| reply.id != current);
    }
    start(speaker, text, &said, npcs, engaged, female)
}

fn focus_reply<'a>(
    variant: Option<&'a source_dialogue::FocusReply>,
    said: &[String],
    female: bool,
) -> Option<&'a str> {
    let variant = variant?;
    ((!variant.female_only || female)
        && variant
            .triggers
            .iter()
            .any(|trigger| contains_words(said, &words(trigger))))
    .then_some(variant.reply.as_str())
}

fn start<K: Copy + PartialEq>(
    speaker: ChatPosition,
    text: &str,
    said: &[String],
    npcs: &[TalkNpc<'_, K>],
    engaged: &mut Option<K>,
    female: bool,
) -> Option<NpcReply<K>> {
    let greeting: Vec<_> = npcs
        .iter()
        .enumerate()
        .flat_map(|(index, npc)| {
            let candidate = |greetings| GreetingNpc {
                actor_id: index as u64,
                position: npc.position,
                greetings,
                talk_range: DEFAULT_TALK_RANGE,
            };
            let alternate = npc
                .entry
                .focus_greet
                .as_ref()
                .filter(|variant| !variant.female_only || female)
                .map(|variant| candidate(variant.triggers.as_slice()));
            std::iter::once(candidate(npc.entry.greetings.as_slice())).chain(alternate)
        })
        .collect();
    let index = usize::try_from(greeted_npc(speaker, text, &greeting)?).ok()?;
    let npc = npcs.get(index)?;
    *engaged = Some(npc.id);
    if let Some(reply) = focus_reply(npc.entry.focus_greet.as_ref(), said, female) {
        return Some(NpcReply {
            id: npc.id,
            text: reply.to_owned(),
            continuation: Vec::new(),
        });
    }
    Some(NpcReply {
        id: npc.id,
        text: npc.entry.greeting_reply.clone(),
        continuation: npc.entry.greeting_continuation.clone(),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn classic_reward_contacts_use_their_authored_messages() -> Result<(), &'static str> {
        let trooper = reward_messages("oteryn:npc.gnome_trooper").ok_or("Gnome Trooper")?;
        assert_eq!(trooper.greet, "Greetings, |PLAYERNAME|.");
        for key in ["gnomargery", "gnombold", "gnomilly", "gnommander"] {
            let messages = reward_messages(&format!("oteryn:npc.{key}")).ok_or(key)?;
            assert_eq!(messages.farewell, "Good bye, |PLAYERNAME|.");
        }
        Ok(())
    }

    #[test]
    fn rotem_valos_promotion_dialogue() -> Result<(), String> {
        use crate::content::npc_catalogue::premium_services::PremiumNpcService;
        use crate::npc_promotion::{prompt, select};

        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let entry = book
            .get("oteryn:npc.rotem_valos")
            .ok_or("Rotem Valos has no production dialogue")?;
        let position = at(100);
        let npcs = [TalkNpc {
            id: "rotem_valos",
            position,
            entry,
        }];
        let mut engaged = None;
        let greeting = talk(position, "hi", &npcs, &mut engaged).ok_or("Rotem Valos greeting")?;
        let service = select("advancement", &entry.premium_services)
            .ok_or("Rotem Valos does not offer advancement")?;
        assert_eq!(
            greeting.text,
            "Welcome to the Adventurers' Guild, my friend."
        );
        assert_eq!(
            service,
            &PremiumNpcService::Promotion {
                service: "oteryn:service.promotion.rotem_valos".into(),
            }
        );
        assert_eq!(
            prompt(service),
            "Do you want to be promoted in your vocation for 20000 gold?"
        );
        for topic in ["promotion", "promotions"] {
            assert!(select(topic, &entry.premium_services).is_none());
            let reply = talk(position, topic, &npcs, &mut engaged).ok_or(topic)?;
            assert_eq!(
                reply.text,
                "A promotion is available to premium account adventurers with some basic experience, at level 20. ... A promotion will increase your health and mana regeneration, help you lose less experience and training if you die, and will give you access to additional useful and powerful spells. ... A promotion is available from me or one of the great leaders of the nations for the cost of 20.000 gold. ... If you are prepared for your promotion, let us talk about your advancement."
            );
        }
        assert!(select("yes", &entry.premium_services).is_none());
        assert!(talk(position, "depot", &npcs, &mut engaged).is_some());
        Ok(())
    }

    #[test]
    fn m04_native_terminal_npcs_have_talk_entries_without_static_keyword_authority()
    -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let keys = [
            "oteryn:npc.tereban",
            "oteryn:npc.malor",
            "oteryn:npc.gabel",
            "oteryn:npc.pemaret",
            "oteryn:npc.costello",
        ];
        let book = NpcTalkBook::from_model_with_native_quests(&model, &keys);
        for key in keys {
            let entry = book
                .get(key)
                .ok_or_else(|| format!("missing native terminal NPC: {key}"))?;
            assert!(
                entry.dialogue_keywords.is_empty(),
                "native terminal rules own {key}"
            );
        }
        Ok(())
    }

    #[test]
    fn goblin_capture_intro_has_source_rafzan_greeting() -> Result<(), String> {
        assert!(reward_callback_npc("oteryn:npc.rafzan"));
        let greeting = reward_messages("oteryn:npc.rafzan").ok_or("Rafzan greeting")?;
        assert_eq!(greeting.greet, "Greetings, |PLAYERNAME|.");
        Ok(())
    }

    #[test]
    fn qengine_reward_npcs_open_only_source_conversations() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        for name in ["morgan", "navigator", "costello", "budrik", "sam"] {
            let key = format!("oteryn:npc.{name}");
            let entry = book
                .get(&key)
                .ok_or_else(|| format!("missing reward conversation {key}"))?;
            assert!(!entry.greeting_reply.is_empty());
            source_dialogue_tests::assert_reward_lore(name, entry);
        }
        let rotem = "oteryn:npc.rotem_valos";
        assert!(!reward_callback_npc(rotem));
        let native_book = NpcTalkBook::from_model_with_native_quests(&model, &[rotem]);
        let entry = native_book.get(rotem).ok_or("Rotem's conversation")?;
        assert!(entry.admitted_dialogue);
        assert!(entry.dialogue_keywords.is_empty());
        assert!(!entry.matches_focus_or_dialogue("map"));
        assert!(!reward_callback_npc("oteryn:npc.unqualified"));
        Ok(())
    }

    #[test]
    fn native_quest_book_admits_only_requested_source_greetings() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        for name in [
            "morgan",
            "navigator",
            "costello",
            "budrik",
            "sam",
            "oldrak",
            "zoltan",
            "rafzan",
        ] {
            let key = format!("oteryn:npc.{name}");
            let entry = book
                .get(&key)
                .ok_or_else(|| format!("missing reward conversation {key}"))?;
            assert!(!entry.greeting_reply.is_empty());
            source_dialogue_tests::assert_reward_lore(name, entry);
        }
        assert!(
            book.get("oteryn:npc.zoltan")
                .ok_or("Zoltan")?
                .greeting_reply
                .contains("student of the arcane arts")
        );
        assert!(!reward_callback_npc("oteryn:npc.unqualified"));
        Ok(())
    }

    #[test]
    fn authored_focus_greetings_take_precedence_over_reward_greetings() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let names = [
            "a_prisoner",
            "boozer",
            "bron",
            "charles",
            "domizian",
            "eroth",
            "oswald",
            "padreia",
            "para_norbert",
            "rashid",
            "rhargu",
            "servant_sentry",
            "spectulus",
            "uzgod",
            "willard",
            "zalamon",
        ];
        let keys = names.map(|name| format!("oteryn:npc.{name}"));
        let native_keys = keys.each_ref().map(String::as_str);
        let book = NpcTalkBook::from_model_with_native_quests(&model, &native_keys);
        for key in native_keys {
            let authored = model
                .npcs()
                .iter()
                .find(|(reference, _)| reference.key == key)
                .and_then(|(_, npc)| npc.bank_dialogue.as_ref())
                .and_then(|dialogue| dialogue.greet.first())
                .ok_or_else(|| format!("no authored greeting for {key}"))?;
            assert_eq!(&book.get(key).ok_or(key)?.greeting_reply, authored, "{key}");
        }
        Ok(())
    }

    #[test]
    fn worldchg_shared_native_benevola_and_orockle_shop_are_closed() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let guardian = book
            .get(DEEP_SEAS_GUARDIAN)
            .ok_or("Deep Seas Guardian native greeting")?;
        assert_eq!(
            guardian.render_source_text(&guardian.greeting_reply, "Helper"),
            "Greetings, Helper."
        );
        assert_eq!(
            guardian.render_source_text(guardian.farewell(), "Helper"),
            "Good bye, Helper."
        );
        assert!(guardian.offers().is_empty());
        assert!(!guardian.bank());
        assert!(guardian.travel_routes.is_empty());
        assert!(guardian.premium_services.is_empty());
        let yeo = book
            .get("oteryn:npc.yeo")
            .ok_or("Yeo native barter greeting")?;
        assert_eq!(yeo.greeting_reply, YEO_GREET);
        assert!(
            yeo.offers().is_empty(),
            "barter cannot enter a free generic shop window"
        );
        let benevola = book
            .get("oteryn:npc.benevola")
            .ok_or("Benevola native greeting")?;
        assert_eq!(benevola.greeting_reply, BENE_GREET);
        assert_eq!(benevola.farewell(), "Good bye.");
        assert!(benevola.offers().is_empty());
        let orockle = book.get(OROCKLE).ok_or("Orockle native shop")?;
        assert!(!orockle.admitted_dialogue);
        assert_eq!(
            orockle.render_source_text(&orockle.greeting_reply, "Helper"),
            "Greetings, Helper."
        );
        assert_eq!(
            orockle.render_source_text(orockle.farewell(), "Helper"),
            "Good bye, Helper."
        );
        assert_eq!(orockle.topic_reply.as_deref(), Some(OROCKLE_TRADE));
        let offers: std::collections::BTreeMap<_, _> = orockle
            .offers()
            .iter()
            .map(|offer| {
                assert_eq!(
                    offer.direction,
                    crate::content::ProjectV2ServiceOfferDirection::SellToPlayer
                );
                (offer.item.key.as_str(), offer.unit_price)
            })
            .collect();
        assert_eq!(orockle.offers().len(), 6);
        assert_eq!(
            offers,
            std::collections::BTreeMap::from([
                ("oteryn:item.tibia.i13974", 150),
                ("oteryn:item.tibia.i13976", 150),
                ("oteryn:item.tibia.i14051", 150),
                ("oteryn:item.tibia.i14052", 150),
                ("oteryn:item.tibia.i14054", 200),
                ("oteryn:item.tibia.i14255", 200),
            ])
        );
        // Sam is independently admitted by QENGINE2's bounded reward callbacks.
        // Alesar remains an unqualified Dialogue-backed merchant.
        assert!(reward_callback_npc("oteryn:npc.sam"));
        let sam = book
            .get("oteryn:npc.sam")
            .ok_or("qualified Sam reward NPC")?;
        source_dialogue_tests::assert_reward_lore("sam", sam);
        assert!(
            model
                .npcs()
                .iter()
                .any(|(key, npc)| { key.key == "oteryn:npc.alesar" && npc.dialogue.is_some() })
        );
        assert!(book.get("oteryn:npc.alesar").is_none());
        assert!(!asks_to_trade_for(OROCKLE, "ariki"));
        Ok(())
    }

    #[test]
    fn worldchg_trader_yasir_closed_native_book_and_keywords() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let entry = book.get(YASIR).ok_or("native Yasir")?;
        assert!(!entry.admitted_dialogue);
        assert_eq!(entry.offers().len(), 812);
        // Global Cyclopedia quotes newly admitted for Yasir, after alias resolution.
        for (id, price) in [
            (5921, 50),
            (9039, 5000),
            (9040, 5000),
            (10299, 15),
            (40527, 120),
            (40528, 135),
            (40529, 175),
            (43739, 5000),
            (43847, 4500),
            (43848, 4200),
            (43856, 5200),
            (43857, 4700),
            (43858, 3000),
            (43859, 5800),
            (43888, 5000),
            (43961, 3400000),
            (43962, 3200000),
            (43963, 5400000),
            (43964, 900000),
            (43965, 950000),
            (43966, 1100000),
            (43967, 1000000),
            (43968, 2000000),
            (44438, 210),
            (44439, 280),
            (44440, 240),
            (44727, 85000),
            (44728, 225000),
            (44729, 580),
            (44736, 385),
            (44737, 540),
            (44738, 480),
            (44739, 620),
            (44740, 810),
            (44741, 560),
            (44742, 950),
            (48253, 2780),
            (50065, 2500000),
            (50066, 1800000),
            (51424, 870),
            (51428, 570),
            (51429, 49000),
            (51430, 46000),
            (51471, 3650),
            (51487, 670),
            (52729, 900000),
            (53778, 580),
            (54128, 500),
            (54268, 2800000),
            (54269, 3400000),
            (54270, 5700000),
            (54363, 670),
            (54364, 900),
            (54611, 110000),
            (54639, 720),
        ] {
            let item = format!("oteryn:item.tibia.i{id}");
            let matches: Vec<_> = entry
                .offers()
                .iter()
                .filter(|offer| {
                    offer.item.key == item
                        && offer.direction
                            == crate::content::ProjectV2ServiceOfferDirection::BuyFromPlayer
                        && offer.currency.is_none()
                })
                .map(|offer| offer.unit_price)
                .collect();
            assert_eq!(matches, [price], "captured Yasir offer {id}");
        }
        let (_, source) = model
            .npcs()
            .iter()
            .find(|(key, _)| key.key == YASIR)
            .ok_or("source Yasir")?;
        let offers: Vec<_> = source
            .services
            .iter()
            .filter_map(|key| model.services().get(key))
            .flat_map(|service| service.offers.iter().cloned())
            .collect();
        assert_eq!(entry.offers(), offers.as_slice());
        // The closed branch must not admit another Dialogue-backed merchant incidentally.
        // Sam is independently admitted by QENGINE2's bounded reward callbacks.
        // Alesar remains an unqualified Dialogue-backed merchant.
        assert!(reward_callback_npc("oteryn:npc.sam"));
        let sam = book
            .get("oteryn:npc.sam")
            .ok_or("qualified Sam reward NPC")?;
        source_dialogue_tests::assert_reward_lore("sam", sam);
        assert!(
            model
                .npcs()
                .iter()
                .any(|(key, npc)| { key.key == "oteryn:npc.alesar" && npc.dialogue.is_some() })
        );
        assert!(book.get("oteryn:npc.alesar").is_none());
        assert_eq!(
            entry.render_source_text(&entry.greeting_reply, "Hero"),
            "Greetings, Hero."
        );
        assert_eq!(entry.farewell(), YASIR_FAREWELL);
        let position = ChatPosition {
            x: 0,
            y: 0,
            floor: 0,
        };
        let npcs = [TalkNpc {
            id: 1u8,
            position,
            entry,
        }];
        let mut engaged = None;
        assert_eq!(
            talk(position, "hi", &npcs, &mut engaged).map(|r| r.text),
            Some(YASIR_GREET.into())
        );
        for (text, expected) in [
            ("name", YASIR_NAME),
            ("job", YASIR_JOB),
            ("passage", YASIR_PASSAGE),
            ("trade", YASIR_JOB),
        ] {
            assert_eq!(
                talk(position, text, &npcs, &mut engaged).map(|r| r.text),
                Some(expected.into())
            );
        }
        // Source ariki opens the window without a speech line or conversation reset.
        assert!(talk(position, "ariki", &npcs, &mut engaged).is_none());
        assert_eq!(engaged, Some(1));
        assert!(asks_to_trade_for(YASIR, "Ariki?"));
        assert!(!asks_to_trade_for("oteryn:npc.sam", "ariki"));
        assert!(!asks_to_trade("ariki"));
        assert!(asks_to_trade_for("oteryn:npc.sam", "trade"));
        assert!(!asks_to_trade_for(YASIR, "marikina"));
        Ok(())
    }

    #[test]
    fn crystal_trade_prices_and_variants_reach_the_shop() -> Result<(), String> {
        #[derive(serde::Deserialize)]
        struct Source {
            shops: Vec<Shop>,
        }
        #[derive(serde::Deserialize)]
        struct Shop {
            npc: String,
            offers: Vec<Offer>,
        }
        #[derive(serde::Deserialize)]
        struct Offer {
            item: u32,
            direction: crate::content::ProjectV2ServiceOfferDirection,
            unit_price: u64,
            sub_type: Option<u16>,
        }
        let source: Source = serde_json::from_str(include_str!(
            "../../../../content/services/trade/crystal-npc-trade.authoring.json"
        ))
        .map_err(|error| error.to_string())?;
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let mut missing = Vec::new();
        for shop in source.shops {
            let npc = format!("oteryn:npc.{}", shop.npc);
            for expected in shop.offers {
                let item = format!("oteryn:item.tibia.i{}", expected.item);
                if !book.get(&npc).is_some_and(|entry| {
                    entry.offers().iter().any(|offer| {
                        offer.item.key == item
                            && offer.direction == expected.direction
                            && offer.unit_price == expected.unit_price
                            && offer.sub_type == expected.sub_type
                    })
                }) {
                    missing.push(format!(
                        "{npc}/{item}/{:?}/{}",
                        expected.direction, expected.unit_price
                    ));
                }
            }
        }
        let cael = book
            .get("oteryn:npc.cael")
            .ok_or("Cael has no focus entry")?;
        use crate::content::npc_catalogue::quest_shops;
        let shops = quest_shops::shops()?;
        for (item, price, tome_count) in [
            (2965, 5000, 6),
            (2966, 1000, 6),
            (10212, 2500, 11),
            (10286, 5000, 12),
        ] {
            let item = format!("oteryn:item.tibia.i{item}");
            let Some(offer) = cael
                .offers()
                .iter()
                .find(|offer| offer.item.key == item && offer.unit_price == price)
            else {
                missing.push(format!("Cael/{item}/{price}"));
                continue;
            };
            let guarded = quest_shops::required(
                shops,
                "oteryn:npc.cael",
                &offer.item,
                offer.direction,
                price,
                1,
            )?
            .ok_or("Cael's offer lacks a tome requirement")?;
            assert!(!quest_shops::eligible(guarded, |_| None));
            assert!(!quest_shops::eligible(guarded, |_| Some(tome_count - 1)));
            assert!(quest_shops::eligible(guarded, |requirement| {
                assert!(requirement.track.ends_with("/tomeof_knowledge"));
                Some(tome_count)
            }));
        }
        assert!(missing.is_empty(), "{missing:?}");
        Ok(())
    }

    #[test]
    fn crystal_npc_services_reach_production_talk_book() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let mut missing = Vec::new();
        for stem in ["adrian", "flavius"] {
            let key = format!("oteryn:npc.{stem}");
            if !book.get(&key).is_some_and(NpcTalkEntry::bank) {
                missing.push(key);
            }
        }
        for stem in [
            "alexander",
            "asima",
            "aurelia",
            "billy",
            "carlos",
            "dixi",
            "hyacinth",
            "lily",
            "obi",
            "willie",
            "zethra",
        ] {
            let key = format!("oteryn:npc.{stem}");
            if !book
                .get(&key)
                .is_some_and(|entry| !entry.offers().is_empty())
            {
                missing.push(key);
            }
        }
        for (stem, keyword, fare, premium, arrival, gate) in [
            ("captain_jack", "tibia", 0, false, (32204, 31756, 6), None),
            ("eremo", "cormaya", 0, false, (33288, 31956, 6), None),
            (
                "ferryman_kamil",
                "meluna",
                0,
                false,
                (32088, 32470, 7),
                None,
            ),
            (
                "ferryman_kamil_meluna",
                "fibula",
                0,
                false,
                (32153, 32457, 7),
                None,
            ),
            (
                "harlow_vengoth",
                "yalahar",
                0,
                false,
                (32837, 31366, 7),
                None,
            ),
            ("hawkhurst", "passage", 400, false, (33710, 32602, 6), None),
            (
                "hawkhurst_ingol",
                "passage",
                400,
                false,
                (33356, 31983, 7),
                None,
            ),
            ("kendra", "thais", 180, true, (32259, 32262, 7), None),
            ("tonar", "passage", 0, false, (33070, 32916, 7), None),
        ] {
            let key = format!("oteryn:npc.{stem}");
            let route = book.get(&key).and_then(|entry| {
                entry
                    .travel_routes
                    .iter()
                    .find(|route| route.keyword == keyword)
            });
            if let Some(binding) = route {
                assert!(!binding.held, "{key}/{keyword}");
                let route = &binding.route;
                assert_eq!(
                    (route.price, route.premium, binding.quest_gate.as_deref()),
                    (fare, premium, gate),
                    "{key}"
                );
                assert_eq!(
                    (
                        route.destination.x,
                        route.destination.y,
                        route.destination.floor
                    ),
                    arrival,
                    "{key}"
                );
                assert_eq!(binding.postman, matches!(stem, "kendra" | "tonar"), "{key}");
            } else {
                missing.push(format!("{key}/{keyword}"));
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
        Ok(())
    }

    #[test]
    fn frodo_and_mordecai_trade_offers_reach_production_talk_book() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        for (key, items) in [
            ("oteryn:npc.frodo", &[3577][..]),
            (
                "oteryn:npc.mordecai",
                &[3180, 3165, 3174, 3152, 3177, 3178][..],
            ),
        ] {
            let entry = book
                .get(key)
                .ok_or_else(|| format!("{key} missing from talk book"))?;
            for item in items {
                let item_key = format!("oteryn:item.tibia.i{item}");
                assert!(
                    entry
                        .offers()
                        .iter()
                        .any(|offer| offer.item.key == item_key),
                    "{key}: {item_key}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn seasonal_merchants_admit_the_donor_shop_and_focus() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let valentina = "oteryn:npc.valentina";
        let entry = book
            .get(valentina)
            .ok_or("Valentina's source shop must open focus")?;
        assert_eq!(
            entry.greeting_reply,
            "Welcome to Valentine's Store. Let's {trade} something?"
        );
        assert_eq!(entry.farewell_reply, "Please come back from time to time.");
        assert_eq!(
            entry.source_walkaway.as_deref(),
            Some(entry.farewell_reply.as_str())
        );
        assert_eq!(entry.offers().len(), 8);
        assert!(
            entry
                .offers()
                .iter()
                .any(|offer| offer.item.key == "oteryn:item.tibia.i21953"
                    && offer.unit_price == 1000)
        );
        let stan = "oteryn:npc.stan";
        let entry = book.get(stan).ok_or("Stan's source shop must open focus")?;
        assert_eq!(entry.offers().len(), 5);
        for (id, price) in [(653, 500), (654, 1000), (655, 1500)] {
            assert!(
                entry
                    .offers()
                    .iter()
                    .any(|offer| offer.item.key == format!("oteryn:item.tibia.i{id}")
                        && offer.unit_price == price)
            );
        }
        Ok(())
    }

    #[test]
    fn only_non_trade_authored_keywords_preempt_the_shop() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let yasir = book.get(YASIR).ok_or("Yasir missing")?;
        for text in ["trade", "ariki", "offers"] {
            assert!(
                !yasir.dialogue_keyword_preempts_trade(YASIR, text),
                "{text}"
            );
        }
        let frodo = book.get("oteryn:npc.frodo").ok_or("Frodo missing")?;
        assert!(frodo.dialogue_keyword_preempts_trade("oteryn:npc.frodo", "news trade"));
        assert!(!frodo.dialogue_keyword_preempts_trade("oteryn:npc.frodo", "trade"));
        Ok(())
    }

    #[test]
    fn sinatuki_focus_and_dialogue_messages_preempt_default_callback() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let entry = book.get("oteryn:npc.sinatuki").ok_or("Sinatuki missing")?;
        for text in [
            "CHUQUA, nupi!",
            "hi nupi",
            "bye nupi",
            "trade nupi",
            "offers nupi",
        ] {
            assert!(entry.matches_focus_or_dialogue(text), "{text}");
        }
        for text in ["nupi", "this nupi", "ochuqua nupi", "byebye nupi"] {
            assert!(!entry.matches_focus_or_dialogue(text), "{text}");
        }
        Ok(())
    }

    #[test]
    fn oriental_trader_committed_dialogue_opens_catalogue_conversation() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let entry = book
            .get("oteryn:npc.yasir")
            .ok_or("Yasir conversation missing")?;
        assert!(!entry.offers().is_empty());
        let npcs = [TalkNpc {
            id: 1_u8,
            position: at(101),
            entry,
        }];
        let mut engaged = None;
        let greeting = talk(at(100), "hi", &npcs, &mut engaged).ok_or("greeting")?;
        // The qualified Lua consumer uses NpcHandler's default greeting;
        // the retained historic XML dialogue does not own this native book.
        assert_eq!(greeting.text, "Greetings, |PLAYERNAME|.");
        assert_eq!(engaged, Some(1));
        let trade = talk(at(100), "trade", &npcs, &mut engaged).ok_or("trade")?;
        assert_eq!(trade.text, "Tje hari ku ne finjala. {Ariki}?");
        let farewell = talk(at(100), "bye", &npcs, &mut engaged).ok_or("farewell")?;
        assert_eq!(farewell.text, "Si, jema ze harun. <waves>");
        assert_eq!(engaged, None);
        Ok(())
    }

    #[test]
    fn monk_pilgrimage_npcs_have_native_conversation_entries() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        for key in ["oteryn:npc.ambassador_manop", "oteryn:npc.enpa_deia_pema"] {
            let entry = book.get(key).ok_or(key)?;
            assert!(entry.greeting_reply.contains("pilgrimage"));
            assert!(!entry.admitted_dialogue);
        }
        Ok(())
    }

    #[test]
    fn endgame_npcs_have_only_their_source_qualified_native_conversation_entries()
    -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        for key in [
            "oteryn:npc.flickering_soul",
            "oteryn:npc.torkada",
            "oteryn:npc.bloodshade_rotten",
            "oteryn:npc.bloodshade_sacrifice",
        ] {
            let entry = book
                .get(key)
                .ok_or_else(|| format!("missing native conversation: {key}"))?;
            assert!(!entry.bank());
            assert!(entry.offers.is_empty());
            assert!(
                entry.dialogue_keywords.is_empty(),
                "stateful script branches belong to the Quest caller"
            );
            let npcs = [TalkNpc {
                id: 1_u8,
                position: at(101),
                entry,
            }];
            let mut engaged = None;
            assert!(talk(at(100), "hi", &npcs, &mut engaged).is_some());
            assert_eq!(engaged, Some(1));
            assert!(
                talk(at(100), "yes", &npcs, &mut engaged).is_none(),
                "greeting admission alone cannot confirm or grant a Quest action"
            );
            assert_eq!(engaged, Some(1));
        }
        for key in [
            "oteryn:npc.flickering_soul_fake",
            "oteryn:npc.bloodshade",
            "oteryn:npc.eremo",
            "",
        ] {
            assert!(
                endgame_greeting(key).is_none(),
                "the exception is an exact closed set"
            );
        }
        Ok(())
    }

    fn entry(name: &str, topic: Option<&str>) -> NpcTalkEntry {
        NpcTalkEntry::new(name, topic)
    }

    fn at(x: i32) -> ChatPosition {
        ChatPosition {
            x,
            y: 100,
            floor: 7,
        }
    }

    fn say(text: &str) -> String {
        text.to_owned()
    }

    #[test]
    fn wayland_all_of_triggers_match_independently_after_greeting() {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .expect("catalogue");
        let model = catalogue.service_model_for_project().expect("model");
        let book = NpcTalkBook::from_model(&model);
        let wayland = book.get("oteryn:npc.wayland_smythers").expect("Wayland");
        let npcs = [TalkNpc {
            id: 1_u8,
            position: at(102),
            entry: wayland,
        }];
        let mut engaged = None;
        assert!(talk(at(100), "hi", &npcs, &mut engaged).is_some());
        let expected = talk(at(100), "cult cultists", &npcs, &mut engaged)
            .expect("canonical order")
            .text;
        for text in ["cultists cult", "cult and cultists", "CULTISTS and CULT"] {
            assert_eq!(
                talk(at(100), text, &npcs, &mut engaged)
                    .map(|reply| reply.text)
                    .as_deref(),
                Some(expected.as_str()),
                "all-of trigger set: {text}"
            );
        }
        for text in ["cult", "cultists", "occult cultists", "cult cultistsx"] {
            assert_ne!(
                talk(at(100), text, &npcs, &mut engaged)
                    .map(|reply| reply.text)
                    .as_deref(),
                Some(expected.as_str()),
                "every whole trigger is required: {text}"
            );
        }
    }

    #[test]
    fn a_conversation_runs_greeting_topic_farewell() {
        let alice = entry("Alice", Some("Alice buys and sells goods."));
        let npcs = [TalkNpc {
            id: 1_u8,
            position: at(102),
            entry: &alice,
        }];
        let mut engaged = None;
        // A topic before a greeting is not answered.
        assert!(talk(at(100), &say("trade"), &npcs, &mut engaged).is_none());
        let reply = talk(at(100), &say("Hello!"), &npcs, &mut engaged).expect("greeted");
        assert_eq!(reply.text, "Greetings, I am Alice.");
        assert_eq!(engaged, Some(1));
        let reply = talk(at(100), &say("what is your job"), &npcs, &mut engaged).expect("topic");
        assert_eq!(reply.text, "Alice buys and sells goods.");
        let reply = talk(at(100), &say("bye"), &npcs, &mut engaged).expect("farewell");
        assert_eq!(reply.text, "Farewell.");
        assert_eq!(engaged, None);
        assert!(talk(at(100), &say("trade"), &npcs, &mut engaged).is_none());
    }

    #[test]
    fn walking_out_of_range_ends_the_conversation() {
        let alice = entry("Alice", None);
        let npcs = [TalkNpc {
            id: 1_u8,
            position: at(102),
            entry: &alice,
        }];
        let mut engaged = Some(1);
        assert!(talk(at(110), &say("trade"), &npcs, &mut engaged).is_none());
        assert_eq!(engaged, None);
        assert!(talk(at(110), &say("hi"), &npcs, &mut engaged).is_none());
    }

    #[test]
    fn an_npc_without_a_service_says_so() {
        let bob = entry("Bob", None);
        let npcs = [TalkNpc {
            id: 2_u8,
            position: at(101),
            entry: &bob,
        }];
        let mut engaged = None;
        talk(at(100), &say("hi"), &npcs, &mut engaged).expect("greeted");
        let reply = talk(at(100), &say("offer"), &npcs, &mut engaged).expect("topic");
        assert_eq!(reply.text, "Bob has nothing to offer right now.");
    }

    #[test]
    fn a_greeting_while_engaged_is_not_answered_again() {
        let (alice, bob) = (entry("Alice", None), entry("Bob", None));
        let alice_only = [TalkNpc {
            id: 1_u8,
            position: at(101),
            entry: &alice,
        }];
        let mut engaged = None;
        talk(at(100), &say("hi"), &alice_only, &mut engaged).expect("greeted");
        assert!(talk(at(100), &say("hello"), &alice_only, &mut engaged).is_none());
        assert_eq!(engaged, Some(1));
        // A greeting that reaches another NPC still moves the conversation there.
        let both = [
            TalkNpc {
                id: 1_u8,
                position: at(104),
                entry: &alice,
            },
            TalkNpc {
                id: 2_u8,
                position: at(101),
                entry: &bob,
            },
        ];
        let reply = talk(at(100), &say("hi"), &both, &mut engaged).expect("greeted");
        assert_eq!((reply.id, engaged), (2, Some(2)));
    }

    #[test]
    fn trade_and_offers_ask_to_trade() {
        assert!(asks_to_trade("trade"));
        assert!(asks_to_trade("what are your offers?"));
        assert!(!asks_to_trade("offer"));
        assert!(!asks_to_trade("hi"));
    }

    #[test]
    fn the_nearest_greeted_npc_answers() {
        let (far, near) = (entry("Far", None), entry("Near", None));
        let npcs = [
            TalkNpc {
                id: 1_u8,
                position: at(103),
                entry: &far,
            },
            TalkNpc {
                id: 2_u8,
                position: at(101),
                entry: &near,
            },
        ];
        let mut engaged = None;
        let reply = talk(at(100), &say("hi"), &npcs, &mut engaged).expect("greeted");
        assert_eq!((reply.id, engaged), (2, Some(2)));
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod bank_dialogue_tests {
    use super::*;
    #[test]
    fn admitted_bank_dialogue_never_generates_an_unmatched_topic_answer() {
        let mut entry = NpcTalkEntry::new("Paulie", None);
        entry.bank = true;
        entry.admitted_dialogue = true;
        entry.greeting_reply = "Welcome to the bank.".into();
        entry.farewell_reply = "Farewell from the admitted Dialogue.".into();
        let position = ChatPosition {
            x: 1,
            y: 1,
            floor: 0,
        };
        let npcs = [TalkNpc {
            id: 1_u8,
            position,
            entry: &entry,
        }];
        let mut engaged = None;
        let greet = "hi";
        assert_eq!(
            talk(position, greet, &npcs, &mut engaged).map(|r| r.text),
            Some("Welcome to the bank.".into())
        );
        for topic in ["job", "offer", "trade", "travel"] {
            assert!(talk(position, topic, &npcs, &mut engaged).is_none());
            assert_eq!(engaged, Some(1));
        }
        let farewell = talk(position, "bye", &npcs, &mut engaged);
        assert_eq!(
            farewell.map(|r| r.text),
            Some("Farewell from the admitted Dialogue.".into())
        );
        assert_eq!(engaged, None);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "repository catalogue qualification")]
mod summer_dialogue_tests {
    use super::*;

    #[test]
    fn summer_population_lore_book_retains_only_literal_admitted_topics() {
        let content =
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content"));
        let catalogue = crate::content::NpcDataCatalogue::load(
            content,
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .expect("catalogue");
        let model = catalogue.service_model_for_project().expect("model");
        let book = NpcTalkBook::from_model(&model);
        for key in ["oteryn:npc.mayor_pocaro", "oteryn:npc.wayland_smythers"] {
            let npc = book.get(key).expect("admitted Summer lore");
            assert!(npc.admitted_dialogue);
            assert!(npc.offers.is_empty());
            assert!(npc.dialogue_keywords.iter().all(literal_keyword));
            assert!(
                !npc.dialogue_keywords.is_empty(),
                "literal lore must survive greeting admission"
            );
            let source = model
                .npcs()
                .iter()
                .find(|(reference, _)| reference.key == key)
                .and_then(|(_, npc)| npc.bank_dialogue.as_ref())
                .expect("authored Dialogue");
            let held = source
                .keywords
                .iter()
                .filter(|keyword| !literal_keyword(keyword))
                .collect::<Vec<_>>();
            assert!(
                !held.is_empty(),
                "the source has multipart branches outside this slice"
            );
            for keyword in held {
                assert!(
                    !npc.dialogue_keywords
                        .iter()
                        .any(|admitted| admitted.key == keyword.key)
                );
            }
        }
        // NPC-TRAVEL-1 already exposes Corsarah's passage service. That talk entry
        // must not admit her authored Dialogue through the Mayor's lore consumer.
        let corsarah = book
            .get("oteryn:npc.captain_corsarah")
            .expect("existing travel service");
        assert!(!corsarah.admitted_dialogue);
        assert!(corsarah.dialogue_keywords.is_empty());
        assert!(corsarah.offers.is_empty());
        assert_eq!(
            corsarah.topic_reply.as_deref(),
            Some("Ask me for a passage to your destination.")
        );
        assert_eq!(
            corsarah
                .travel_routes
                .iter()
                .map(|route| route.keyword.as_str())
                .collect::<Vec<_>>(),
            ["venore"]
        );
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "repository Grizzly dialogue qualification"
)]
mod grizzly_dialogue_tests {
    use super::*;

    #[test]
    fn grizzly_native_task_npc_is_reachable_from_the_real_dialogue_catalogue() {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .expect("catalogue");
        let model = catalogue.service_model_for_project().expect("model");
        let book = NpcTalkBook::from_model(&model);
        let entry = book
            .get("oteryn:npc.grizzly_adams")
            .expect("native Grizzly dialogue");
        assert_eq!(
            entry.offers().len(),
            56,
            "all sourced offers pass native Item admission"
        );
        for (points, count) in [(9, 0), (10, 40), (20, 41), (40, 46), (70, 56)] {
            assert_eq!(
                entry
                    .offers()
                    .iter()
                    .filter(
                        |offer| crate::content::npc_catalogue::grizzly_shop::visible(
                            "oteryn:npc.grizzly_adams",
                            offer,
                            Some(points)
                        )
                    )
                    .count(),
                count
            );
        }
        let position = ChatPosition {
            x: 1,
            y: 1,
            floor: 0,
        };
        let npcs = [TalkNpc {
            id: 1_u8,
            position,
            entry,
        }];
        let mut engaged = None;
        let greeting = talk(position, "hi", &npcs, &mut engaged).expect("greeting");
        assert!(greeting.text.contains("Paw and Fur"));
        assert_eq!(engaged, Some(1));
        assert!(
            entry
                .topic_reply
                .as_deref()
                .is_some_and(|text| text.contains("tasks"))
        );
    }
    #[test]
    fn liquid_black_source_npcs_open_without_granting_access() -> Result<(), String> {
        let at = |x| ChatPosition { x, y: 1, floor: 0 };
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = NpcTalkBook::from_model(&model);
        let key = "oteryn:npc.scrutinon";
        let entry = book.get(key).ok_or(key)?;
        let npcs = [TalkNpc {
            id: 1_u8,
            position: at(101),
            entry,
        }];
        let mut engaged = None;
        let greeting = talk(at(100), "hi", &npcs, &mut engaged).ok_or("greeting")?;
        assert!(greeting.text.contains("watching your fate"));
        assert_eq!(engaged, Some(1));
        assert!(talk(at(100), "yes", &npcs, &mut engaged).is_none());
        // Spectulus's greeting reads Sea of Light, outside batch2; coordinator
        // https://github.com/Oteryn/Oteryn-Game/pull/2844#issuecomment-6589521017 §6.
        assert!(book.get("oteryn:npc.spectulus").is_none());
        Ok(())
    }
}

#[cfg(test)]
#[path = "npc_talk/entity_names_tests.rs"]
mod entity_names_tests;
#[cfg(test)]
mod dark_trails_admission_tests {
    #[test]
    fn dark_trails_ezebeth_opens_the_real_conversation() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let book = super::NpcTalkBook::from_model(&model);
        let entry = book
            .get("oteryn:npc.ezebeth")
            .ok_or("Ezebeth conversation is not admitted")?;
        assert_eq!(entry.farewell(), "Good bye, |PLAYERNAME|.");
        for key in [
            "a_beggar",
            "barazbaz",
            "elliott",
            "jacob",
            "quandons_ghost",
            "roswitha",
            "sholley",
            "terrence",
        ] {
            assert!(
                book.get(&format!("oteryn:npc.{key}")).is_some(),
                "missing {key}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod s10_tests {
    #[test]
    fn s10_healers_reach_production_talk_book() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = super::NpcTalkBook::from_model(&model);
        for key in [
            "isimov",
            "rahkem",
            "rock_with_a_soft_spot",
            "tibra",
            "tyrias",
            "cipfried",
            "dallheim",
            "zerbrus",
            "hector_the_mentor",
        ] {
            let key = format!("oteryn:npc.{key}");
            assert!(book.get(&key).is_some(), "healer missing: {key}");
        }
        Ok(())
    }
    #[test]
    fn s10_nonpremium_blessing_givers_reach_production_talk_book() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = super::NpcTalkBook::from_model(&model);
        for stem in ["norf", "humphrey", "edala", "quentin", "kawill", "pydar"] {
            let key = format!("oteryn:npc.{stem}");
            let entry = book
                .get(&key)
                .ok_or_else(|| format!("unavailable blessing NPC {key}"))?;
            assert!(
                crate::npc_promotion::select("blessing", &entry.premium_services).is_some(),
                "{key}"
            );
        }
        for stem in ["ishebad", "enpa_rudra", "emperor_rehal"] {
            let key = format!("oteryn:npc.{stem}");
            let entry = book
                .get(&key)
                .ok_or_else(|| format!("unavailable promotion NPC {key}"))?;
            assert!(
                crate::npc_promotion::select("promotion", &entry.premium_services).is_some(),
                "{key}"
            );
        }
        Ok(())
    }

    #[test]
    fn s10_ungated_source_travel_reaches_the_production_talk_book() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = super::NpcTalkBook::from_model(&model);
        for (stem, keyword, price, x, y, floor) in [
            ("scrutinon", "ab'dendriel", 0, 32734, 31668, 6),
            ("scrutinon", "edron", 0, 33175, 31764, 6),
            ("scrutinon", "venore", 0, 32954, 32022, 6),
            ("scrutinon", "darashia", 0, 33289, 32480, 6),
            ("rapanaio_isle_of_evil", "kazordoon", 0, 32700, 31990, 15),
            ("a_ghostly_sage", "help", 0, 32834, 32275, 9),
        ] {
            let key = format!("oteryn:npc.{stem}");
            let entry = book
                .get(&key)
                .ok_or_else(|| format!("unavailable travel NPC {key}"))?;
            let route = entry
                .travel_routes
                .iter()
                .find(|route| route.keyword == keyword)
                .ok_or_else(|| format!("missing {key}/{keyword}"))?;
            assert!(!route.held, "{key}/{keyword}");
            assert!(!route.route.premium);
            assert_eq!(route.route.price, price);
            assert_eq!(
                (
                    route.route.destination.x,
                    route.route.destination.y,
                    route.route.destination.floor
                ),
                (x, y, floor)
            );
        }
        let calassa = book
            .get("oteryn:npc.captain_max")
            .and_then(|entry| {
                entry
                    .travel_routes
                    .iter()
                    .find(|route| route.keyword == "calassa")
            })
            .ok_or("Calassa route must reach the paid travel owner")?;
        assert!(
            calassa.quest_gate.is_some(),
            "the paid owner must retain the access predicate"
        );
        for key in ["oteryn:npc.rapanaio_boat", "oteryn:npc.dalbrect"] {
            assert!(
                book.get(key)
                    .is_none_or(|entry| entry.travel_routes.is_empty()),
                "quest-only route escaped admission: {key}"
            );
        }
        let key = "oteryn:npc.dalbrect";
        let native_book = super::NpcTalkBook::from_model_with_native_quests(&model, &[key]);
        let passage = native_book
            .get(key)
            .and_then(|entry| {
                entry
                    .travel_routes
                    .iter()
                    .find(|route| route.keyword == "passage")
            })
            .ok_or("native Dalbrect passage")?;
        let [requirement] = passage.route.required_quest_tracks.as_slice() else {
            return Err("Dalbrect passage must carry one quest requirement".into());
        };
        assert_eq!(
            requirement.track,
            "oteryn:quest-progress/quest/u7_24/the_white_raven_monastery/passage"
        );
        assert_eq!((requirement.minimum, requirement.maximum), (2, None));
        Ok(())
    }

    #[test]
    fn s10_source_registered_bankers_reach_the_production_talk_book() -> Result<(), String> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = super::NpcTalkBook::from_model(&model);
        for stem in [
            "atur",
            "ebenizer",
            "eighty",
            "elgar",
            "eva",
            "ferks",
            "finarfin",
            "gnomillion",
            "jefrey",
            "jessica",
            "kaya",
            "kepar",
            "lokur",
            "murim",
            "muzir",
            "naji",
            "raffael",
            "rokyn",
            "siestaar",
            "sissek",
            "suzy",
            "tesha",
            "virgil",
            "znozel",
            "wentworth",
        ] {
            let key = format!("oteryn:npc.{stem}");
            let entry = book
                .get(&key)
                .ok_or_else(|| format!("unavailable banker {key}"))?;
            assert!(entry.bank(), "bank service missing for {key}");
        }
        // The owner excludes Dawnport; an existing NPC must not gain this new service.
        let dawnport = model
            .npcs()
            .iter()
            .find(|(reference, _)| reference.key == "oteryn:npc.plunderpurse")
            .map(|(_, npc)| npc)
            .ok_or("Plunderpurse source NPC absent")?;
        assert!(
            !dawnport
                .services
                .iter()
                .any(|service| service.key == "oteryn:service.bank.standard"),
            "Dawnport banker escaped the S10 scope"
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "npc_talk/questpc8_source_tests.rs"]
mod questpc8_source_tests;

#[cfg(test)]
mod qnpcfx_m10_greeting_tests {
    use super::*;
    #[test]
    fn production_reward_greetings_admit_all_m10_npcs_without_fixture_overrides() {
        for key in [
            "oldrak",
            "henricus",
            "kulag_the_guard",
            "grof_the_guard",
            "tim_the_guard",
            "walter_the_guard",
            "miles_the_guard",
        ] {
            let key = format!("oteryn:npc.{key}");
            assert!(reward_callback_npc(&key));
            assert!(
                reward_messages(&key)
                    .is_some_and(|r| !r.greet.is_empty() && !r.farewell.is_empty())
            );
        }
    }
}
