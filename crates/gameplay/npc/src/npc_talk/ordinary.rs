//! The ordinary NPC talk rows of `content/npcs/talk`: which NPC has which role, and the lines of
//! its own. The rules that read them stay in Rust.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::content::ProjectV2DialogueKeyword;
use crate::r4_entries::R4_NPCS_TALK;

/// A closed rule that an NPC takes part in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Role {
    /// Admits its conversation as a native quest speaker.
    NativeQuestSpeaker,
    /// A rune seller that uses its authored focus messages.
    RuneShop,
    /// A shop with literal or default focus messages.
    LiteralShopFocus,
    /// Focus messages and literal topics of the regional placement pass.
    Regional,
    /// An explicitly qualified literal lore contact.
    LoreContact,
    /// Its authored lore opens while it has no service.
    AuthoredLore,
    /// The native quest greeting does not open it.
    QuestGreetingHeld,
    /// Only a native quest caller opens it.
    NativeCallerOnly,
    /// Its quest-gated ferry routes need a native quest caller.
    QuestGatedFerry,
    /// A merchant with its authored focus messages and `job` topic.
    JobFocusMerchant,
    /// Walks away with its authored line.
    AuthoredWalkaway,
    /// Keeps its literal topics beside a passage.
    LiteralTopicsBesidePassage,
    /// A ferry that greets with its authored lines.
    AuthoredPassageFocus,
    /// Opens with the default lines for a native quest caller.
    NativeDefaultFocus,
    /// As a catalogue merchant it has no greeting words.
    SilentMerchantGreeting,
    /// A native consumer owns its dialogue; the Dialogue is not admitted.
    NativeDialogue,
    /// Its lines carry the player name template.
    NameTemplates,
    /// Keeps the reward contact greeting over an authored one.
    ContactGreeting,
    /// A speaker of the Isle of Evil document.
    IsleOfEvil,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Keyword {
    trigger: String,
    reply: String,
}

/// The literal single-line topics of `keywords`, in order.
pub(super) fn keywords(keywords: &[Keyword]) -> Vec<ProjectV2DialogueKeyword> {
    keywords
        .iter()
        .map(|keyword| ProjectV2DialogueKeyword {
            key: keyword.trigger.clone(),
            triggers: vec![keyword.trigger.clone()],
            reply: vec![keyword.reply.clone()],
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Opening {
    greet: String,
    farewell: String,
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    keywords: Vec<Keyword>,
}

impl Opening {
    /// Greeting, farewell, topic line and topics for the NPC called `name`.
    pub(super) fn messages(
        &self,
        name: &str,
    ) -> (
        String,
        String,
        Option<String>,
        Vec<ProjectV2DialogueKeyword>,
    ) {
        (
            self.greet.replace("{name}", name),
            self.farewell.clone(),
            self.topic.clone(),
            keywords(&self.keywords),
        )
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DarkTrails {
    pub(super) greet: Option<String>,
    pub(super) greet_reply: Option<String>,
    pub(super) farewell_reply: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    npc: String,
    #[serde(default, rename = "note")]
    _note: serde::de::IgnoredAny,
    #[serde(default)]
    roles: Vec<Role>,
    pub(super) greetings: Option<Vec<String>>,
    pub(super) opening: Option<Opening>,
    pub(super) native_opening: Option<Opening>,
    pub(super) late_opening: Option<Opening>,
    pub(super) endgame_greeting: Option<String>,
    pub(super) reward_greet: Option<String>,
    #[serde(default)]
    pub(super) reward_keywords: Vec<Keyword>,
    #[serde(default)]
    pub(super) held_offers: Vec<String>,
    pub(super) trade_keyword: Option<String>,
    pub(super) dark_trails: Option<DarkTrails>,
    pub(super) lore_topics: Option<Vec<String>>,
    pub(super) lore_greeting: Option<String>,
    pub(super) greet_override: Option<String>,
    source: Option<String>,
}

/// One line that `catalogue_revision` includes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    npc: String,
    field: Field,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Field {
    Source,
    Greet,
    Farewell,
    Topic,
    Keyword(String),
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    #[serde(default)]
    shared_world: Vec<Part>,
    #[serde(default)]
    trader: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    #[serde(default, rename = "note")]
    _note: serde::de::IgnoredAny,
    #[serde(default)]
    revision: Revision,
    npcs: Vec<Row>,
}

/// The rows of every document, in document and row order.
#[derive(Default)]
pub(super) struct Talk {
    rows: Vec<Row>,
    index: HashMap<String, usize>,
    shared_world: String,
    trader: String,
}

impl Talk {
    pub(super) fn row(&self, npc: &str) -> Option<&Row> {
        self.rows.get(*self.index.get(npc)?)
    }

    pub(super) fn has(&self, npc: &str, role: Role) -> bool {
        self.row(npc).is_some_and(|row| row.roles.contains(&role))
    }

    #[cfg(test)]
    pub(super) fn dark_trails_npcs(&self) -> impl Iterator<Item = &str> {
        self.rows
            .iter()
            .filter(|row| row.dark_trails.is_some())
            .map(|row| row.npc.as_str())
    }

    /// The NPCs with `role`, in document and row order.
    pub(super) fn with_role(&self, role: Role) -> impl Iterator<Item = &str> {
        self.rows
            .iter()
            .filter(move |row| row.roles.contains(&role))
            .map(|row| row.npc.as_str())
    }

    /// The shared World-change NPC lines of `catalogue_revision`, NUL separated.
    pub(super) fn shared_world_material(&self) -> &str {
        &self.shared_world
    }

    /// The trader lines of `catalogue_revision`, NUL separated.
    pub(super) fn trader_material(&self) -> &str {
        &self.trader
    }

    fn material(&self, parts: &[Part]) -> Result<String, String> {
        let lines = parts
            .iter()
            .map(|part| {
                let row = self.row(&part.npc);
                let opening = row.and_then(|row| row.opening.as_ref());
                match &part.field {
                    Field::Source => row.and_then(|row| row.source.as_ref()),
                    Field::Greet => opening.map(|lines| &lines.greet),
                    Field::Farewell => opening.map(|lines| &lines.farewell),
                    Field::Topic => opening.and_then(|lines| lines.topic.as_ref()),
                    Field::Keyword(trigger) => opening.and_then(|lines| {
                        lines
                            .keywords
                            .iter()
                            .find(|keyword| keyword.trigger == *trigger)
                            .map(|keyword| &keyword.reply)
                    }),
                }
                .map(String::as_str)
                .ok_or_else(|| format!("no revision line {:?} of {}", part.field, part.npc))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(lines.join("\0"))
    }
}

/// Reads the `(file name, text)` documents; an error names the file.
pub(super) fn load(documents: &[(&str, &str)]) -> Result<Talk, String> {
    let mut talk = Talk::default();
    let mut revisions = Vec::new();
    let mut keys = BTreeSet::new();
    for (name, text) in documents {
        let document =
            serde_json::from_str::<Document>(text).map_err(|error| format!("{name}: {error}"))?;
        if document.schema != 1 {
            return Err(format!("{name}: talk schema"));
        }
        for row in document.npcs {
            if !row.npc.starts_with("oteryn:npc.") {
                return Err(format!("{name}: not an NPC key: {}", row.npc));
            }
            if !keys.insert(row.npc.clone()) {
                return Err(format!("{name}: duplicate talk row {}", row.npc));
            }
            talk.index.insert(row.npc.clone(), talk.rows.len());
            talk.rows.push(row);
        }
        revisions.push((name, document.revision));
    }
    let (mut shared_world, mut trader) = (Vec::new(), Vec::new());
    for (name, revision) in revisions {
        for (parts, lines) in [
            (revision.shared_world, &mut shared_world),
            (revision.trader, &mut trader),
        ] {
            if !parts.is_empty() {
                lines.push(
                    talk.material(&parts)
                        .map_err(|error| format!("{name}: {error}"))?,
                );
            }
        }
    }
    talk.shared_world = shared_world.join("\0");
    talk.trader = trader.join("\0");
    Ok(talk)
}

/// The embedded documents; the boot refuses an invalid one.
pub(super) fn document() -> Result<&'static Talk, &'static str> {
    static DATA: OnceLock<Result<Talk, String>> = OnceLock::new();
    DATA.get_or_init(|| load(R4_NPCS_TALK))
        .as_ref()
        .map_err(String::as_str)
}

/// The embedded rows. An invalid document admits none of them.
pub(super) fn data() -> &'static Talk {
    static EMPTY: OnceLock<Talk> = OnceLock::new();
    document().unwrap_or_else(|_| EMPTY.get_or_init(Talk::default))
}

pub(super) fn row(npc: &str) -> Option<&'static Row> {
    data().row(npc)
}

pub(super) fn has(npc: &str, role: Role) -> bool {
    data().has(npc, role)
}
