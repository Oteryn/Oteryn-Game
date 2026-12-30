//! Closed native quest death bindings with qualified source witnesses.
//! HeartBossDeath: creaturescripts_heart_boss_death.lua:26-138 (room players);
//! Court Warlock: court_warlock_fight.lua:323-329 (room players);
//! MagmaBubbleDeath: creaturescripts_magma_bubble_death.lua:12-23 (damage map);
//! GoblinLeaderDeath: creaturescripts_goblin_leader_kill.lua:3-8 (candidates before the XP split).
//! Herald: Crystal 9f5a72c creaturescripts_herald_of_fire.lua:43-45, present top-damage player and shared-XP party.
use super::reward_callbacks::OutfitReward;
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use serde::{Deserialize, de::IgnoredAny};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub track: String,
    pub default: i64,
    /// A projected catalogue initial cannot stand in for an earned storage write.
    #[serde(default)]
    pub require_stored: bool,
    pub from: Comparison,
    #[serde(default)]
    pub set: Option<i64>,
    #[serde(default)]
    pub add: Option<i64>,
    #[serde(default)]
    pub raise_to: Option<i64>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    kind: String,
    #[serde(default)]
    value: i64,
    #[serde(default)]
    maximum: i64,
}
impl Comparison {
    fn comparison(&self) -> Result<QuestComparison, String> {
        match self.kind.as_str() {
            "any" => Ok(QuestComparison::Any),
            "eq" => Ok(QuestComparison::Eq(self.value)),
            "ne" => Ok(QuestComparison::Ne(self.value)),
            "lt" => Ok(QuestComparison::Lt(self.value)),
            "le" => Ok(QuestComparison::Le(self.value)),
            "ge" => Ok(QuestComparison::Ge(self.value)),
            "between" if self.value <= self.maximum => {
                Ok(QuestComparison::Between(self.value, self.maximum))
            }
            _ => Err("unknown source death comparison".into()),
        }
    }
    fn accepts(&self, value: i64) -> bool {
        match self.kind.as_str() {
            "any" => true,
            "eq" => value == self.value,
            "ne" => value != self.value,
            "lt" => value < self.value,
            "le" => value <= self.value,
            "ge" => value >= self.value,
            "between" => (self.value..=self.maximum).contains(&value),
            _ => false,
        }
    }
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub creature: String,
    #[serde(default)]
    creature_aliases: Vec<String>,
    pub transition: String,
    pub effects: Vec<Effect>,
    /// Account appearance granted in the same transaction as the death transition.
    #[serde(default)]
    pub outfit_reward: Option<OutfitReward>,
    pub room: Option<[i32; 5]>,
    #[serde(default)]
    pub reward_destination: Option<super::world_callbacks::Position>,
    /// Credit only an exact terminal from this admitted encounter callback.
    #[serde(default)]
    pub encounter_source: Option<String>,
    /// Canonical account outfit grant for this qualified room death.
    #[serde(default)]
    pub base_outfit: Option<String>,
    #[serde(default)]
    pub achievement: Option<String>,
    /// Account mount of a damage-credit death. The rule's achievement goes only with a mount
    /// this death unlocked. Crystal 201189f creaturescripts_tentugly_death.lua:12-19.
    #[serde(default)]
    pub mount_reward: Option<String>,
    /// A qualified room death credits only a room player who dealt damage.
    #[serde(default)]
    pub requires_damage: bool,
    /// Damage captures candidates only. The XP split selects one before the write.
    #[serde(default)]
    pub highest_experience_only: bool,
    /// A qualified local source rule may require the present most-damage player.
    #[serde(default)]
    pub top_damage_only: bool,
    /// Crystal onDeathForParty uses the present top-damage player's shared-XP roster.
    #[serde(default)]
    pub top_damage_party: bool,
    #[serde(default)]
    pub protected_victory: Option<bool>,
    define_transition: bool,
    #[serde(default)]
    refine_computed: bool,
    #[serde(default)]
    completes: bool,
    #[serde(default)]
    pub encounter_only: bool,
    /// Only mission-start guards are revision predecessors for cumulative counters.
    /// Counter increments from earlier queued deaths must not invalidate later ones.
    pub epoch_tracks: Option<Vec<String>>,
    // Provenance is carried by the content document and has no runtime effect.
    #[serde(default, rename = "sources")]
    _sources: IgnoredAny,
    #[serde(default, rename = "chosen_stage")]
    _chosen_stage: IgnoredAny,
    #[serde(skip)]
    pub quest: String,
}
impl Rule {
    /// False requires an admitted protected encounter victory, either outcome.
    /// True requires all of the exact protected actors to survive that victory.
    pub fn admits_protected_survivors(&self, observed: Option<bool>) -> bool {
        self.protected_victory
            .is_none_or(|preserved| observed.is_some_and(|survived| !preserved || survived))
    }

    /// True when this rule replaces a SOURCE-computed transition with an exact one.
    pub fn refines_computed(&self) -> bool {
        self.refine_computed
    }

    pub fn matches_creature(&self, creature: &str) -> bool {
        self.creature == creature || self.creature_aliases.iter().any(|alias| alias == creature)
    }

    pub fn has_required_storage(&self, stored: &BTreeMap<String, i64>) -> bool {
        self.effects
            .iter()
            .all(|e| !e.require_stored || stored.contains_key(&e.track))
    }

    pub fn active(&self, tracks: &BTreeMap<String, i64>) -> bool {
        self.effects.iter().all(|e| {
            e.from
                .accepts(tracks.get(&e.track).copied().unwrap_or(e.default))
        })
    }
    /// Room or damage evidence without a qualified party observation.
    pub fn recipient(&self, position: [i32; 3], dealt_damage: bool) -> bool {
        self.recipient_with_party(position, dealt_damage, false)
    }

    pub fn recipient_with_party(
        &self,
        position: [i32; 3],
        dealt_damage: bool,
        in_top_damage_party: bool,
    ) -> bool {
        if self.requires_damage && !dealt_damage {
            return false;
        }
        if self.top_damage_party {
            return in_top_damage_party;
        }
        match self.room {
            Some([x1, y1, x2, y2, z]) => {
                position[2] == z
                    && (x1..=x2).contains(&position[0])
                    && (y1..=y2).contains(&position[1])
            }
            None => dealt_damage,
        }
    }
    fn computed_predecessor(mut transition: QuestTransition) -> QuestTransition {
        for effect in &mut transition.effects {
            effect.effect = QuestEffectKind::Computed;
        }
        transition
    }

    pub(super) fn transition(&self) -> Result<QuestTransition, String> {
        Ok(QuestTransition {
            key: self.transition.clone(),
            quest: self.quest.clone(),
            effects: self
                .effects
                .iter()
                .map(|e| {
                    Ok(QuestEffect {
                        track: e.track.clone(),
                        from: e.from.comparison()?,
                        effect: match (e.set, e.add, e.raise_to) {
                            (Some(value), None, None) => QuestEffectKind::Set(value),
                            (None, Some(value), None) => QuestEffectKind::Add(value),
                            (None, None, Some(value)) => QuestEffectKind::RaiseTo(value),
                            _ => return Err("ambiguous source death effect".into()),
                        },
                    })
                })
                .collect::<Result<_, String>>()?,
            completes: self.completes,
            experience: None,
            world_change: None,
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u8,
    runtime_enabled: bool,
    quest: String,
    rules: Vec<Rule>,
    tracks: Vec<Track>,
    #[serde(default, rename = "inputs")]
    _inputs: IgnoredAny,
    #[serde(default, rename = "scope")]
    _scope: IgnoredAny,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    key: String,
    initial: i64,
    min: i64,
    max: i64,
}
const ELEMENTAL_DEATHS: &[u8] =
    include_bytes!("../../../../../content/quests/native-death-bindings/elemental-spheres.json");
const LIBRARY_DEATHS: &[u8] =
    include_bytes!("../../../../../content/quests/native-death-bindings/q115-secret-library.json");
// The Arbaziloth rules stay the first rules of the registry.
const DOCUMENTS: &[&[u8]] = &[
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/no-rest-for-the-wicked.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/between-the-lines.json"),
    LIBRARY_DEATHS,
    include_bytes!("../../../../../content/quests/native-death-bindings/cradle-of-monsters.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/dream-courts.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/qmech-m24-a_piece_of_cake.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/qmech-m24-ancient_tombs.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/qmech-m24-targuna-herald.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-heart_of_destruction.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-rascoohan_outfits_quest.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-the_order_of_the_stag.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-tower_defence_quest.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-the_primal_ordeal.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/q115-feaster.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/uneasy-alliance.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/royal-bounacean-advisor.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/secret-service.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/the-first-dragon.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/the-new-frontier-arena.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/thieves-guild.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/too-hot-finale.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/threatened-dreams.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/dark-trails.json"),
    ELEMENTAL_DEATHS,
    include_bytes!("../../../../../content/quests/native-death-bindings/feaster-of-souls.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/kilmaresh.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/liquid-black.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/gravedigger-of-drefia.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/rookie-guard.json"),
];
const SHARED_DOCUMENT_COUNT: usize = DOCUMENTS.len();

fn parse_document(bytes: &[u8]) -> Result<Document, String> {
    let doc: Document = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if doc.schema != 1 || !doc.runtime_enabled {
        return Err("source quest death binding disabled".into());
    }
    Ok(doc)
}

fn load_documents(entries: &[(&str, &str)]) -> Result<Vec<Document>, String> {
    let mut documents = DOCUMENTS
        .iter()
        .map(|bytes| parse_document(bytes))
        .collect::<Result<Vec<_>, _>>()?;
    documents.reserve(entries.len());
    for &(name, json) in entries {
        documents
            .push(parse_document(json.as_bytes()).map_err(|error| format!("{name}: {error}"))?);
    }
    Ok(documents)
}

use crate::quest::native_facts::facts;

facts! {
    "../../../../../content/quests/native-facts/source-deaths.json",
    pub ARBAZILOTH_ENRAGED: text,
    HARD_KILLS: text,
    DOOR: text,
    pub HARD_UNLOCK: text,
    pub HARD_INCREMENT: text,
    HARD_FIRST_CLEAR: text,
    HARD_FIRST_CLEAR_WITH_DOOR_PROGRESS: text,
    ARBAZILOTH_FIRST_CLEAR: text,
    ARBAZILOTH_FIRST_CLEAR_WITH_DOOR_PROGRESS: text,
    PRIMAL_MENACE: text,
    LIBRARY_REWARDS: text,
    LIBRARY_TRANSITIONS: text,
}

pub fn is_arbaziloth_first_clear(transition: &str) -> bool {
    matches!(
        transition,
        ARBAZILOTH_FIRST_CLEAR
            | ARBAZILOTH_FIRST_CLEAR_WITH_DOOR_PROGRESS
            | HARD_FIRST_CLEAR
            | HARD_FIRST_CLEAR_WITH_DOOR_PROGRESS
    )
}

pub fn arbaziloth_hard_transitions() -> impl Iterator<Item = &'static str> {
    rules()
        .into_iter()
        .flatten()
        .filter(|rule| rule.creature == ARBAZILOTH_ENRAGED)
        .map(|rule| rule.transition.as_str())
}

/// Choose the operation from the saved tracks while holding the Character lock.
pub fn arbaziloth_hard_counter(tracks: &BTreeMap<String, i64>) -> Option<&'static str> {
    [HARD_UNLOCK, HARD_INCREMENT]
        .into_iter()
        .find(|key| rule(key).is_some_and(|rule| rule.active(tracks)))
}

pub const ARBAZILOTH_HARD_COUNTER_TRACKS: [&str; 2] = [HARD_KILLS, DOOR];

pub fn is_arbaziloth_hard_counter(key: &str) -> bool {
    matches!(key, HARD_UNLOCK | HARD_INCREMENT)
}

struct Registry {
    documents: Vec<Document>,
    rules: Vec<Rule>,
}

fn load_registry(entries: &[(&str, &str)]) -> Result<Registry, String> {
    let documents = load_documents(entries)?;
    let mut rules = Vec::new();
    let mut transitions = BTreeSet::new();
    let mut quests = BTreeSet::new();
    let mut tracks = BTreeSet::new();
    for (index, doc) in documents.iter().enumerate() {
        let name = index
            .checked_sub(SHARED_DOCUMENT_COUNT)
            .and_then(|index| entries.get(index));
        let entry = name.is_some();
        let named = |error: String| match name {
            Some((name, _)) => format!("{name}: {error}"),
            None => error,
        };
        let new_quest = quests.insert(&doc.quest);
        if entry
            && (!new_quest
                || !doc.quest.starts_with(super::const_profile::QUEST_PREFIX)
                || !super::valid_quest_key(&doc.quest)
                || doc.rules.is_empty())
        {
            return Err(named(format!(
                "invalid or duplicate source death quest: {}",
                doc.quest
            )));
        }
        for track in &doc.tracks {
            if !tracks.insert(&track.key) && entry {
                return Err(named(format!(
                    "duplicate source death track: {}",
                    track.key
                )));
            }
        }
        for source in &doc.rules {
            if entry && source.matches_creature(PRIMAL_MENACE) {
                return Err(named(format!(
                    "reserved source death rule: {}",
                    source.transition
                )));
            }
            let new_transition = transitions.insert(source.transition.clone());
            // Already owned atomically by character_hazard/primal.rs.
            if source.creature == PRIMAL_MENACE {
                continue;
            }
            let mut rule = source.clone();
            rule.quest.clone_from(&doc.quest);
            validate_rule(&rule).map_err(named)?;
            if !new_transition {
                return Err(named(format!(
                    "duplicate source death transition: {}",
                    rule.transition
                )));
            }
            rules.push(rule);
        }
    }
    Ok(Registry { documents, rules })
}

fn validate_rule(rule: &Rule) -> Result<(), String> {
    if rule.epoch_tracks.as_ref().is_some_and(|guards| {
        guards.is_empty()
            || guards
                .iter()
                .any(|key| !rule.effects.iter().any(|e| &e.track == key))
    }) {
        return Err("invalid source death mission guards".into());
    }
    if rule.effects.is_empty()
        || (rule.reward_destination.is_some() && rule.room.is_none())
        || rule.encounter_source.as_ref().is_some_and(|source| {
            rule.room.is_none() || !source.starts_with("oteryn:quest-callback/")
        })
        || rule.base_outfit.as_ref().is_some_and(|key| {
            rule.encounter_source.is_none()
                || !key.strip_suffix("/quest-grant/0").is_some_and(|outfit| {
                    outfit.starts_with("oteryn:outfit.") && super::valid_quest_key(outfit)
                })
        })
        || rule.achievement.as_ref().is_some_and(|key| {
            // An exact encounter callback (Feaster), or the arena death of an encounter
            // sequence: Crystal 201189f8 the_new_frontier/creaturescripts_tirecz_kill.lua
            // grants Champion of Chazorai to the arena spectators from Tirecz's own
            // onDeath. Such a rule is encounter-only, defines its transition and names the
            // arena room; world_callbacks binds it to the sequence's last wave creature.
            (rule.encounter_source.is_none()
                && !(rule.encounter_only
                    && rule.define_transition
                    && rule.room.is_some()
                    && rule.reward_destination.is_none()
                    && rule.base_outfit.is_none()
                    && !rule.requires_damage
                    && !rule.top_damage_only
                    && !rule.top_damage_party)
                && rule.mount_reward.is_none())
                || !key.starts_with("oteryn:achievement/")
                || !super::valid_quest_key(key)
        })
        || rule.mount_reward.as_ref().is_some_and(|key| {
            rule.encounter_source.is_some()
                || rule.encounter_only
                || rule.room.is_some()
                || rule.top_damage_only
                || rule.top_damage_party
                || !key.starts_with("oteryn:content.mount.")
                || !super::valid_quest_key(key)
        })
        || (rule.define_transition && rule.refine_computed)
        || (rule.top_damage_party && (rule.top_damage_only || rule.room.is_some()))
    {
        return Err(format!("invalid source death rule: {}", rule.transition));
    }
    rule.transition()?;
    Ok(())
}

fn registry() -> Result<&'static Registry, &'static str> {
    static REGISTRY: OnceLock<Result<Registry, String>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| load_registry(crate::r4_entries::R4_NATIVE_DEATH_BINDINGS))
        .as_ref()
        .map_err(String::as_str)
}

pub fn rules() -> Result<&'static [Rule], &'static str> {
    Ok(&registry()?.rules)
}
pub fn rule(key: &str) -> Option<&'static Rule> {
    rules().ok()?.iter().find(|rule| rule.transition == key)
}
pub fn tracks_creature(creature: &str) -> bool {
    rules().is_ok_and(|rules| {
        rules
            .iter()
            .any(|rule| !rule.encounter_only && rule.matches_creature(creature))
    })
}

pub fn active(tracks: &BTreeMap<String, i64>) -> Vec<&'static str> {
    active_with_storage(tracks, tracks)
}

pub fn active_with_storage(
    tracks: &BTreeMap<String, i64>,
    stored: &BTreeMap<String, i64>,
) -> Vec<&'static str> {
    rules().map_or_else(
        |_| Vec::new(),
        |rules| {
            rules
                .iter()
                .filter(|r| {
                    !r.encounter_only
                        && r.reward_destination.is_none()
                        && r.creature != ARBAZILOTH_ENRAGED
                        && r.has_required_storage(stored)
                        && r.active(tracks)
                })
                .map(|r| r.transition.as_str())
                .collect()
        },
    )
}
/// Preserve the selected-route definition while adding the Library encounter and report tracks.
pub(super) fn retain_secret_library_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    let library: Document =
        serde_json::from_slice(LIBRARY_DEATHS).map_err(|error| error.to_string())?;
    let tracks: BTreeMap<_, _> = catalogue
        .tracks
        .iter()
        .filter(|(key, track)| {
            track.quest == library.quest.as_str()
                && !library.tracks.iter().any(|new| &new.key == *key)
        })
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let rewards = super::reward_callbacks::load()?;
    let new_reward_keys: Vec<_> = rewards
        .iter()
        .filter(|row| row.key.starts_with(LIBRARY_REWARDS))
        .map(super::reward_callbacks::reward_rule_key)
        .collect::<Result<_, _>>()?;
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, value)| {
            value.quest == library.quest.as_str()
                && value
                    .effects
                    .iter()
                    .all(|effect| tracks.contains_key(&effect.track))
                && !key.starts_with(LIBRARY_REWARDS)
                && !key.starts_with(LIBRARY_TRANSITIONS)
                && !new_reward_keys.contains(key)
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    let hash = super::definition_hash(library.quest.as_str(), &tracks, &transitions);
    let defaults = tracks
        .values()
        .map(|track| (track.key.clone(), track.initial))
        .collect();
    catalogue
        .predecessors
        .entry(library.quest.as_str().into())
        .or_default()
        .push(super::NpcDefinitionPredecessor { hash, defaults });
    Ok(())
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    extend_catalogue(catalogue, registry().map_err(str::to_owned)?)
}

fn extend_catalogue(
    catalogue: QuestStateCatalogue,
    registry: &Registry,
) -> Result<QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks;
    let mut transitions = catalogue.transitions;
    for (index, doc) in registry.documents.iter().enumerate() {
        for track in &doc.tracks {
            let candidate = QuestTrack {
                key: track.key.clone(),
                quest: doc.quest.clone(),
                initial: track.initial,
                min: track.min,
                max: track.max,
            };
            if let Some(current) = tracks.get(&track.key) {
                if index >= SHARED_DOCUMENT_COUNT || current != &candidate {
                    return Err(format!("source death track conflict: {}", track.key));
                }
            } else {
                tracks.insert(track.key.clone(), candidate);
            }
        }
    }
    let entry_rule_count = registry.documents[SHARED_DOCUMENT_COUNT..]
        .iter()
        .map(|doc| doc.rules.len())
        .sum::<usize>();
    let shared_rule_count = registry.rules.len() - entry_rule_count;
    for (index, rule) in registry.rules.iter().enumerate() {
        if rule.refine_computed {
            let candidate = rule.transition()?;
            // A refined transition is idempotent for a catalogue extended earlier.
            let existing = transitions.get(&rule.transition);
            if existing != Some(&candidate)
                && existing != Some(&Rule::computed_predecessor(candidate.clone()))
            {
                return Err(format!(
                    "source death computed predecessor missing: {}",
                    rule.transition
                ));
            }
            transitions.insert(rule.transition.clone(), candidate);
        } else if rule.define_transition {
            let candidate = rule.transition()?;
            if let Some(existing) = transitions.insert(rule.transition.clone(), candidate.clone())
                && (index >= shared_rule_count || existing != candidate)
            {
                return Err(format!(
                    "source death transition conflict: {}",
                    rule.transition
                ));
            }
        } else if transitions.get(&rule.transition) != Some(&rule.transition()?) {
            return Err(format!(
                "source death transition missing: {}",
                rule.transition
            ));
        }
    }
    QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions.into_values().collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

/// Keep the exact prior definition for saves pinned before source qualification.
pub(super) fn retain_computed_predecessors(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    let mut refinements = BTreeMap::new();
    for rule in rules()?.iter().filter(|rule| rule.refine_computed) {
        if let Some(current) = catalogue.transition(&rule.transition) {
            refinements
                .entry(&rule.quest)
                .or_insert_with(Vec::new)
                .push(current.clone());
        }
    }
    for (quest, refined) in refinements {
        let mut transitions: BTreeMap<_, _> = catalogue
            .transitions
            .iter()
            .filter(|(_, transition)| &transition.quest == quest)
            .map(|(key, transition)| (key.clone(), transition.clone()))
            .collect();
        let predecessors = catalogue.predecessors.entry(quest.clone()).or_default();
        let mut retain = |transitions: &BTreeMap<_, _>| {
            predecessors.push(super::NpcDefinitionPredecessor {
                hash: super::definition_hash(quest, &catalogue.tracks, transitions),
                defaults: Default::default(),
            });
        };
        // Independent death rules may ship separately. Keep the exact plan before
        // each individual refinement as well as the original all-computed plan.
        if refined.len() > 1 {
            for current in &refined {
                transitions.insert(
                    current.key.clone(),
                    Rule::computed_predecessor(current.clone()),
                );
                retain(&transitions);
                transitions.insert(current.key.clone(), current.clone());
            }
        }
        for current in refined {
            transitions.insert(current.key.clone(), Rule::computed_predecessor(current));
        }
        retain(&transitions);
    }
    Ok(())
}

fn elemental_deaths() -> Result<&'static Document, &'static str> {
    static DOCUMENT: OnceLock<Result<Document, String>> = OnceLock::new();
    DOCUMENT
        .get_or_init(|| parse_document(ELEMENTAL_DEATHS))
        .as_ref()
        .map_err(String::as_str)
}

/// Closed donor callback owned atomically by the native death settlement.
pub fn overlord(creature: &str) -> Option<&'static Rule> {
    if !elemental_deaths()
        .ok()?
        .rules
        .iter()
        .any(|rule| rule.creature == creature)
    {
        return None;
    }
    rules().ok()?.iter().find(|rule| rule.creature == creature)
}

/// Exact predecessor of the additive Elemental Spheres death callback. Existing
/// tracks and transitions are unchanged; only the four callbacks and flag are new.
pub fn overlord_predecessor(
    catalogue: &QuestStateCatalogue,
) -> Result<QuestStateCatalogue, String> {
    let document = elemental_deaths()?;
    let quest = document.quest.as_str();
    let [flag] = document.tracks.as_slice() else {
        return Err("expected one Elemental Spheres flag".into());
    };
    QuestStateCatalogue::new(
        catalogue.content_revision.clone(),
        catalogue
            .tracks
            .values()
            .filter(|track| track.quest == quest && track.key != flag.key)
            .cloned()
            .collect(),
        catalogue
            .transitions
            .values()
            .filter(|transition| {
                transition.quest == quest
                    && !document
                        .rules
                        .iter()
                        .any(|rule| rule.transition == transition.key)
            })
            .cloned()
            .collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

pub(super) fn retain_overlord_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    let document = elemental_deaths()?;
    let quest = document.quest.as_str();
    let previous = overlord_predecessor(catalogue)?;
    let hash = previous
        .definition_hash(quest)
        .ok_or("Elemental Spheres predecessor missing")?;
    let defaults = previous
        .declared_tracks()
        .map(|track| (track.key.clone(), track.initial))
        .collect();
    let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
    if !predecessors
        .iter()
        .any(|predecessor| predecessor.hash == hash)
    {
        predecessors.push(super::NpcDefinitionPredecessor { hash, defaults });
    }
    Ok(())
}

#[cfg(test)]
mod r4a4_source_deaths;

#[cfg(test)]
#[path = "source_deaths_tests.rs"]
mod tests;

/// True when `transition` is an existing, non-completing PrepareDeath reward
/// transition that only moves `received_track` off its initial value.
pub fn valid_prepare_death_transition(
    catalogue: &QuestStateCatalogue,
    transition: &str,
    received_track: &str,
) -> bool {
    let Some(track) = catalogue.track(received_track) else {
        return false;
    };
    catalogue.transition(transition).is_some_and(|transition| {
        transition.quest == track.quest && !transition.completes
            && transition.experience.is_none() && transition.world_change.is_none()
            && matches!(&transition.effects[..], [effect]
                if effect.track == track.key
                    && effect.from == QuestComparison::Eq(track.initial)
                    && matches!(effect.effect, QuestEffectKind::Set(value) if value != track.initial))
    })
}
