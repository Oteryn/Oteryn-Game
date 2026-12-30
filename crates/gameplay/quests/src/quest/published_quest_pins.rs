//! Exact definition pins captured from published and reviewed quest catalogues.
//! The pin tables are rows in `content/quests/published-pins/r4_<name>.json`.
use super::{NpcDefinitionPredecessor, QuestStateCatalogue, valid_quest_key};
use crate::r4_entries::{R4_PUBLISHED_PINS, parse_rows};
use serde::Deserialize;
use std::sync::OnceLock;

type DefinitionHash = [u8; 32];

pub(super) const fn hash(hex: &[u8; 64]) -> DefinitionHash {
    const fn digit(byte: u8) -> u8 {
        if byte.is_ascii_digit() {
            byte - b'0'
        } else {
            byte - b'a' + 10
        }
    }
    let mut output = [0; 32];
    let mut index = 0;
    while index < output.len() {
        output[index] = digit(hex[2 * index]) * 16 + digit(hex[2 * index + 1]);
        index += 1;
    }
    output
}

// Measured from the canonical loader with and without the four Ancient Feud clocks.
#[cfg(test)]
pub(super) const GRIMVALE_PRE_ANCIENT_FEUD: DefinitionHash =
    hash(b"76292da59bfc706d8cf0d82b909ac5e24b10fa8a8bc75df864bf324b8767e11c");

#[cfg(test)]
const SCATTERBRAINED_BEFORE_JOURNEY: DefinitionHash =
    hash(b"c4c74a7363b38c496add8a8fd3f81a39729f225efde2debb4857d660017b702c");
const TROLL_SABOTAGE_PRE_NPC: DefinitionHash =
    hash(b"f20fac3b939f0dbc0553079fd2894eb82c2e098e82944370cfecf0c150c49d96");

type GameplayPredecessors = (&'static str, DefinitionHash, &'static [DefinitionHash]);

/// One row of an entry file. `note` records how a pin was measured.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Row {
    /// Citation-only refreshes that keep the published save identity.
    CitationRefresh {
        quest: String,
        refreshed: Vec<String>,
        published: String,
        #[serde(default, rename = "note")]
        _note: Option<String>,
    },
    Gameplay(GroupRow),
    /// The native route, which is also loaded without authored bindings.
    NativeGameplay(GroupRow),
    AuthoredGameplay(GroupRow),
    Daily(GroupRow),
    TokenExchange(GroupRow),
    HuntWrath(GroupRow),
    /// The tracks and transitions that a binding added to a published Quest.
    QuestSlice {
        quest: String,
        added_tracks: Vec<String>,
        added_transitions: Vec<String>,
        #[serde(default, rename = "note")]
        _note: Option<String>,
    },
    DailyNpc {
        quest: String,
        active: String,
        current_npc: String,
        previous: String,
        added_tracks: Vec<String>,
        #[serde(default, rename = "note")]
        _note: Option<String>,
    },
    ContentTrainSuccessor {
        quest: String,
        unit: String,
        train: String,
        #[serde(default, rename = "note")]
        _note: Option<String>,
    },
    NpcSnapshot {
        quest: String,
        active: String,
        saved: String,
        replacement: String,
        #[serde(default, rename = "note")]
        _note: Option<String>,
    },
    SourceRoute {
        quest: String,
        saved: String,
        #[serde(default, rename = "note")]
        _note: Option<String>,
    },
}

/// A current definition and the saved definitions that it still accepts.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupRow {
    quest: String,
    current: String,
    previous: Vec<String>,
    #[serde(default, rename = "note")]
    _note: Option<String>,
}

type Group = (String, DefinitionHash, Vec<DefinitionHash>);

#[derive(PartialEq)]
struct QuestSlice {
    quest: String,
    added_tracks: Vec<String>,
    added_transitions: Vec<String>,
}

/// A pre-NPC save: the tracks in `added_tracks` first appeared after it.
#[derive(PartialEq)]
struct DailyNpc {
    quest: String,
    active: DefinitionHash,
    current_npc: DefinitionHash,
    previous: DefinitionHash,
    added_tracks: Vec<String>,
}

/// The validated rows by kind, each in the order of the files and their rows.
struct Tables {
    citation_refreshes: Vec<(String, Vec<DefinitionHash>, DefinitionHash)>,
    gameplay: Vec<Group>,
    native_gameplay: Vec<Group>,
    authored_gameplay: Vec<Group>,
    daily: Vec<Group>,
    token_exchange: Vec<Group>,
    hunt_wrath: Vec<Group>,
    quest_slices: Vec<QuestSlice>,
    daily_npc: Vec<DailyNpc>,
    content_train_successors: Vec<(String, DefinitionHash, DefinitionHash)>,
    npc_snapshots: Vec<(String, DefinitionHash, DefinitionHash, DefinitionHash)>,
    source_routes: Vec<(String, DefinitionHash)>,
}

impl Tables {
    const fn empty() -> Self {
        Self {
            citation_refreshes: Vec::new(),
            gameplay: Vec::new(),
            native_gameplay: Vec::new(),
            authored_gameplay: Vec::new(),
            daily: Vec::new(),
            token_exchange: Vec::new(),
            hunt_wrath: Vec::new(),
            quest_slices: Vec::new(),
            daily_npc: Vec::new(),
            content_train_successors: Vec::new(),
            npc_snapshots: Vec::new(),
            source_routes: Vec::new(),
        }
    }

    fn insert(&mut self, row: Row) -> Result<(), String> {
        match row {
            Row::CitationRefresh {
                quest,
                refreshed,
                published,
                ..
            } => add(
                &mut self.citation_refreshes,
                (quest_key(quest)?, digests(&refreshed)?, digest(&published)?),
            ),
            Row::Gameplay(row) => add(&mut self.gameplay, group(row)?),
            Row::NativeGameplay(row) => add(&mut self.native_gameplay, group(row)?),
            Row::AuthoredGameplay(row) => add(&mut self.authored_gameplay, group(row)?),
            Row::Daily(row) => add(&mut self.daily, group(row)?),
            Row::TokenExchange(row) => add(&mut self.token_exchange, group(row)?),
            Row::HuntWrath(row) => add(&mut self.hunt_wrath, group(row)?),
            Row::QuestSlice {
                quest,
                added_tracks,
                added_transitions,
                ..
            } => {
                // A row without transitions would apply to every catalogue.
                if added_transitions.is_empty() {
                    return Err("empty transition list".to_owned());
                }
                add(
                    &mut self.quest_slices,
                    QuestSlice {
                        quest: quest_key(quest)?,
                        added_tracks: keys(added_tracks, "oteryn:quest-progress/")?,
                        added_transitions: keys(added_transitions, "oteryn:quest-")?,
                    },
                )
            }
            Row::DailyNpc {
                quest,
                active,
                current_npc,
                previous,
                added_tracks,
                ..
            } => add(
                &mut self.daily_npc,
                DailyNpc {
                    quest: quest_key(quest)?,
                    active: digest(&active)?,
                    current_npc: digest(&current_npc)?,
                    previous: digest(&previous)?,
                    added_tracks: keys(added_tracks, "oteryn:quest-progress/")?,
                },
            ),
            Row::ContentTrainSuccessor {
                quest, unit, train, ..
            } => add(
                &mut self.content_train_successors,
                (quest_key(quest)?, digest(&unit)?, digest(&train)?),
            ),
            Row::NpcSnapshot {
                quest,
                active,
                saved,
                replacement,
                ..
            } => add(
                &mut self.npc_snapshots,
                (
                    quest_key(quest)?,
                    digest(&active)?,
                    digest(&saved)?,
                    digest(&replacement)?,
                ),
            ),
            Row::SourceRoute { quest, saved, .. } => add(
                &mut self.source_routes,
                (quest_key(quest)?, digest(&saved)?),
            ),
        }
    }
}

fn add<T: PartialEq>(table: &mut Vec<T>, row: T) -> Result<(), String> {
    if table.contains(&row) {
        return Err("duplicate row".to_owned());
    }
    table.push(row);
    Ok(())
}

fn group(row: GroupRow) -> Result<Group, String> {
    Ok((
        quest_key(row.quest)?,
        digest(&row.current)?,
        digests(&row.previous)?,
    ))
}

fn quest_key(key: String) -> Result<String, String> {
    let quest = key.starts_with("oteryn:quest.") || key.starts_with("oteryn:quest/");
    if quest && valid_quest_key(&key) {
        Ok(key)
    } else {
        Err(format!("invalid Quest {key}"))
    }
}

fn keys(keys: Vec<String>, prefix: &str) -> Result<Vec<String>, String> {
    for (number, key) in keys.iter().enumerate() {
        if !key.starts_with(prefix) || !valid_quest_key(key) || keys[..number].contains(key) {
            return Err(format!("invalid or repeated key {key}"));
        }
    }
    Ok(keys)
}

fn digest(text: &str) -> Result<DefinitionHash, String> {
    <&[u8; 64]>::try_from(text.as_bytes())
        .ok()
        .filter(|hex| {
            hex.iter()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
        .map(hash)
        .ok_or_else(|| format!("invalid hash {text}"))
}

fn digests(texts: &[String]) -> Result<Vec<DefinitionHash>, String> {
    if texts.is_empty() {
        return Err("empty hash list".to_owned());
    }
    texts.iter().map(|text| digest(text)).collect()
}

fn parse(documents: &[(&str, &str)]) -> Result<Tables, String> {
    let mut tables = Tables::empty();
    for document in documents {
        let rows = parse_rows::<Row>(std::slice::from_ref(document))?;
        for (number, (name, row)) in rows.into_iter().enumerate() {
            tables
                .insert(row)
                .map_err(|error| format!("{name}: {error} at row {}", number + 1))?;
        }
    }
    Ok(tables)
}

fn loaded() -> &'static Result<Tables, String> {
    static TABLES: OnceLock<Result<Tables, String>> = OnceLock::new();
    TABLES.get_or_init(|| parse(R4_PUBLISHED_PINS))
}

/// The lookups below cannot report an invalid document, so the loader refuses it first.
pub(super) fn check() -> Result<(), String> {
    loaded().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn tables() -> &'static Tables {
    static EMPTY: Tables = Tables::empty();
    loaded().as_ref().unwrap_or(&EMPTY)
}

fn citation_refreshes()
-> impl Iterator<Item = (&'static str, &'static [DefinitionHash], DefinitionHash)> {
    tables()
        .citation_refreshes
        .iter()
        .map(|(quest, refreshed, published)| (quest.as_str(), refreshed.as_slice(), *published))
}

fn groups(rows: &'static [Group]) -> impl Iterator<Item = GameplayPredecessors> {
    rows.iter()
        .map(|(quest, current, previous)| (quest.as_str(), *current, previous.as_slice()))
}

fn gameplay_predecessors() -> impl Iterator<Item = GameplayPredecessors> {
    groups(&tables().gameplay)
}

fn native_gameplay_predecessors() -> impl Iterator<Item = GameplayPredecessors> {
    groups(&tables().native_gameplay)
}

fn authored_gameplay_predecessors() -> impl Iterator<Item = GameplayPredecessors> {
    groups(&tables().authored_gameplay)
}

fn daily_predecessors() -> impl Iterator<Item = GameplayPredecessors> {
    groups(&tables().daily)
}

fn token_exchange_predecessors() -> impl Iterator<Item = GameplayPredecessors> {
    groups(&tables().token_exchange)
}

fn hunt_wrath_predecessors() -> impl Iterator<Item = GameplayPredecessors> {
    groups(&tables().hunt_wrath)
}

fn content_train_successors() -> impl Iterator<Item = (&'static str, DefinitionHash, DefinitionHash)>
{
    tables()
        .content_train_successors
        .iter()
        .map(|(quest, unit, train)| (quest.as_str(), *unit, *train))
}

fn npc_snapshot_predecessors()
-> impl Iterator<Item = (&'static str, DefinitionHash, DefinitionHash, DefinitionHash)> {
    tables()
        .npc_snapshots
        .iter()
        .map(|(quest, active, saved, replacement)| (quest.as_str(), *active, *saved, *replacement))
}

fn source_route_predecessors() -> impl Iterator<Item = (&'static str, DefinitionHash)> {
    tables()
        .source_routes
        .iter()
        .map(|(quest, saved)| (quest.as_str(), *saved))
}

/// The pin of its `source_route` row, for saved-character fixtures.
#[cfg(any(test, feature = "test-support"))]
pub(super) const DRAGON_CORPSE_PREDECESSOR: (&str, DefinitionHash) = (
    "oteryn:quest.dragon_corpse_quest",
    hash(b"ba645250c7b9827e710e57059c40e56ba56c1950c76433932125927c670b2f06"),
);

pub(super) fn retain_source_route_predecessors(catalogue: &mut QuestStateCatalogue) {
    for (quest, saved) in source_route_predecessors() {
        if catalogue
            .definition_hash(quest)
            .is_some_and(|current| current != saved)
        {
            catalogue
                .predecessors
                .entry(quest.into())
                .or_default()
                .push(NpcDefinitionPredecessor {
                    hash: saved,
                    defaults: Default::default(),
                });
        }
    }
}

// Published by the production loader on main at 95e63dc1c, before Dread Lord.
#[cfg(test)]
pub(super) const BROTHERHOOD_BEFORE_DREAD_LORD: DefinitionHash =
    hash(b"4269816e523e2daa58821cadf770d45b98da24e8d149800499f151904dee2905");

// The pkq2 Tibia Tales and Cursed Crystal source cohorts extend this successor.
const TIBIA_TALES_TRAIN_SUCCESSOR: DefinitionHash =
    hash(b"08ddd97de427afb52741eacdef7781de95f438f5a86a88915d484b447e885db7");
const TIBIA_TALES_WITHOUT_ARITO_REFERRAL: DefinitionHash =
    hash(b"3e47096ea96ec29008c3666724672aeea3489bcd8e02ce3131c5be0a2837f05f");
// Captured from the production loader after adding Spider Cult and Jack on Lion's Rock.
const TIBIA_TALES_WITH_PHYSICAL_JOURNEYS: DefinitionHash =
    hash(b"7ec129cef0ae11103d4a1f10606771fba84890f6b9b68ced98457323083b3738");

const TIBIA_TALES_WITH_LIONS_ROCK: DefinitionHash =
    hash(b"97df564833d439d17ea75888b3cafc53c7551b489aa52f58b2dc4640f8c38362");

// q115 train 2 adds Arito's task to the physical journeys, measured with
// quest_definition_hashes on the train merged with origin/staging 9a08f65d7a.
const TIBIA_TALES_WITH_ARITOS_TASK: DefinitionHash =
    hash(b"2b5ae2fa3f6196d1708ab4d839b174a1f673636f85b84516ce5c860d748779c3");

// q115 train 3 adds the default-zero Arito entrance track and the Nomads Land
// callbacks to staging's Physical Journeys definition. Measured without the
// hidden-threats and fountain additions (tibia_tales_before_fountain) on train 3
// merged with origin/staging 1ba2acf1cc.
const TIBIA_TALES_WITH_ARITO_ENTRANCE: DefinitionHash =
    hash(b"c41bc0c269af7991629083436ab30d0f38edb3f6269466683616e1d90a80b15e");

// The quest audit batch corrects the Cursed Crystal blood step and start reward and
// the Lions Rock tear text. Measured without the hidden-threats and fountain
// additions (tibia_tales_before_fountain) on 604e3a48c1.
const TIBIA_TALES_AFTER_QUEST_AUDIT: DefinitionHash =
    hash(b"2789ae6b0907bb9aeda4278b7af3956c744e6c5d2d74018dede2bfd367dc3578");

// The quest repair batch changes the Tibia Tales routes. Measured without the hidden-threats
// and fountain additions (tibia_tales_before_fountain).
const TIBIA_TALES_AFTER_QUEST_REPAIR: DefinitionHash =
    hash(b"614137e7fbf6c3ab8e7f61566e593492146a7227bb097f5109981cc71516e722");
fn is_content_train_successor(
    quest: &str,
    current: DefinitionHash,
    active: Option<DefinitionHash>,
) -> bool {
    content_train_successors()
        .any(|(owner, unit, train)| owner == quest && unit == current && active == Some(train))
}

fn is_successor(quest: &str, current: DefinitionHash, active: Option<DefinitionHash>) -> bool {
    active == Some(current)
        || (quest == TIBIA_TALES
            && (active == Some(TIBIA_TALES_AFTER_QUEST_AUDIT)
                || active == Some(TIBIA_TALES_AFTER_QUEST_REPAIR)))
        || (quest == TIBIA_TALES
            && current != TIBIA_TALES_WITH_ARITO_ENTRANCE
            && (active == Some(TIBIA_TALES_WITH_ARITO_ENTRANCE)
                || active == Some(TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                || active == Some(TIBIA_TALES_WITH_LIONS_ROCK)
                || active == Some(TIBIA_TALES_WITH_PHYSICAL_JOURNEYS)
                || active == Some(TIBIA_TALES_WITH_ARITOS_TASK)
                || (current != TIBIA_TALES_WITHOUT_ARITO_REFERRAL
                    && active == Some(TIBIA_TALES_TRAIN_SUCCESSOR))))
        || is_content_train_successor(quest, current, active)
}

pub(super) fn published_hash(quest: &str, current: DefinitionHash) -> DefinitionHash {
    citation_refreshes()
        .find(|(owner, refreshed, _)| *owner == quest && refreshed.contains(&current))
        .map_or(current, |(_, _, published)| published)
}

const TIBIA_TALES: &str = "oteryn:quest.tibia_tales";

/// Reconstruct the published Tibia Tales definition by removing only q115's
/// additive tracks and callbacks (hidden threats and the Lions Rock fountain).
/// Accept it only if it matches a known pin: Lions Rock, or the Arito entrance
/// pin it became in the composed q115 train.
fn before_hidden_threats(catalogue: &QuestStateCatalogue) -> Option<DefinitionHash> {
    catalogue.transition("oteryn:quest-callback/hidden-threats/heat-first")?;
    let tracks: Vec<_> = catalogue
        .tracks
        .values()
        .filter(|track| track.quest == TIBIA_TALES)
        .cloned()
        .collect();
    let transitions: Vec<_> = catalogue
        .transitions
        .values()
        .filter(|transition| transition.quest == TIBIA_TALES)
        .cloned()
        .collect();
    let rebuilt = QuestStateCatalogue::new(
        catalogue.content_revision(),
        tracks.clone(),
        transitions.clone(),
    )
    .ok()?;
    if rebuilt.definition_hash(TIBIA_TALES) != catalogue.definition_hash(TIBIA_TALES) {
        return None;
    }
    let previous = QuestStateCatalogue::new(
        catalogue.content_revision(),
        tracks
            .into_iter()
            .filter(|track| !is_tibia_tales_addition_track(&track.key))
            .collect(),
        transitions
            .into_iter()
            .filter(|transition| !is_tibia_tales_addition_transition(&transition.key))
            .collect(),
    )
    .ok()?
    .definition_hash(TIBIA_TALES)?;
    (previous == TIBIA_TALES_WITH_LIONS_ROCK
        || previous == TIBIA_TALES_WITH_ARITO_ENTRANCE
        || previous == TIBIA_TALES_AFTER_QUEST_AUDIT
        || previous == TIBIA_TALES_AFTER_QUEST_REPAIR)
        .then_some(previous)
}

/// A Tibia Tales track added by the hidden-threats unit or the Lions Rock fountain.
/// Every predecessor reconstruction strips both addition sets.
fn is_tibia_tales_addition_track(key: &str) -> bool {
    key == super::lions_rock::FOUNTAIN_CLOCK
        || key
            .strip_prefix("oteryn:quest-progress/quest/u11_50/hidden_threats/")
            .is_some_and(|suffix| {
                matches!(
                    suffix,
                    "forge_uses"
                        | "corym_works_door01"
                        | "corym_works_door02"
                        | "corym_works_door03"
                )
            })
}

/// A Tibia Tales callback added by the hidden-threats unit or the Lions Rock fountain.
fn is_tibia_tales_addition_transition(key: &str) -> bool {
    super::lions_rock::FOUNTAIN_TRANSITIONS.contains(&key)
        || key.starts_with("oteryn:quest-callback/hidden-threats/")
}

// The exact replacement NPC snapshots have the same absent-track defaults as the
// earlier live snapshots. Preserve both under the measured active definition.
fn retain_npc_snapshot_predecessors(catalogue: &mut QuestStateCatalogue) {
    let tibia_tales_prior = before_hidden_threats(catalogue);
    for (quest, active, saved, replacement) in npc_snapshot_predecessors() {
        if active_before_fountain(catalogue, quest) != Some(active)
            && !(quest == TIBIA_TALES && tibia_tales_prior == Some(active))
        {
            continue;
        }
        let defaults = match quest {
            "oteryn:quest.grave_danger_quest" => catalogue
                .declared_tracks()
                .filter(|track| track.quest == quest)
                .map(|track| (track.key.clone(), track.initial))
                .collect(),
            "oteryn:quest.hero_of_rathleton_quest" => {
                let Some(defaults) = super::npc_rules::legacy_definition_hash(catalogue, quest)
                    .and_then(|latest| {
                        super::npc_rules::legacy_defaults(catalogue, quest, &latest)
                    })
                else {
                    continue;
                };
                defaults.clone()
            }
            // The NPC pin now also covers the Lions Rock fountain clock; the
            // replacement snapshot predates it.
            super::lions_rock::QUEST
                if super::npc_rules::legacy_defaults(catalogue, quest, &replacement).is_none() =>
            {
                let Some(defaults) = super::npc_rules::legacy_definition_hash(catalogue, quest)
                    .and_then(|latest| {
                        super::npc_rules::legacy_defaults(catalogue, quest, &latest)
                    })
                else {
                    continue;
                };
                let mut defaults = defaults.clone();
                defaults.remove(super::lions_rock::FOUNTAIN_CLOCK);
                defaults
            }
            _ => {
                let Some(defaults) =
                    super::npc_rules::legacy_defaults(catalogue, quest, &replacement)
                else {
                    continue;
                };
                defaults.clone()
            }
        };
        let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
        for pin in [saved, replacement] {
            if let Some(previous) = predecessors.iter_mut().find(|entry| entry.hash == pin) {
                previous.defaults.clone_from(&defaults);
            } else {
                predecessors.push(NpcDefinitionPredecessor {
                    hash: pin,
                    defaults: defaults.clone(),
                });
            }
        }
    }
}

/// Keep the published plan markers when this package refreshes a shard or
/// placement index citation. The live documents retain their exact citations.
pub(super) fn preserve_plan_citations(sources: &mut [String]) {
    const REFRESHES: &[(&str, &str, &str)] = &[
        (
            "canonical:content/quests/definitions/quests-00000-00099.json:1#",
            "fa447fc76c3dcb81f9b7da83bfaa926588a132c79d603dcc8500786053a4e6f6",
            "aa7c8f0615324ce8dbbdbeba70f8452bd008b3ea67758ca859a3ee5627d43dbd",
        ),
        (
            "canonical:content/quests/definitions/quests-00100-00199.json:1#",
            "3aa8003127f2d71f3cf81429aea9e4e970a6e9cb631240e98490cbf3b7673b53",
            "e798c93b28212c0c26dcb2b588c7b09f949617947cb44ffd6ac5ad9271257d08",
        ),
        (
            "canonical:content/quests/definitions/quests-00200-00299.json:1#",
            "82a0071497344a02ea912d4b8be220557fdd1b7aeb4292dfb76eb88246117ab9",
            "93396f2035c3efe01e973db299172b86f00ec18359917f34ae0043abba3ff610",
        ),
        (
            "content/world/placements/index.json:1:",
            "7ea2556fd4cb665aa606b8655ea90128a10011b219a499b6e0ee44424f5e06d6",
            "42215599a78bde380c790ee79b9369756d0af55a7226a40ad2535c4974f877bd",
        ),
    ];
    for source in sources {
        let Some((citation, digest)) = source.rsplit_once(":sha256:") else {
            continue;
        };
        if let Some(&(_, _, published)) = REFRESHES
            .iter()
            .find(|&&(prefix, refreshed, _)| source.starts_with(prefix) && digest == refreshed)
        {
            source.replace_range(citation.len() + ":sha256:".len().., published);
        }
    }
}

pub(super) fn retain_predecessors(catalogue: &mut QuestStateCatalogue) {
    let prior = before_hidden_threats(catalogue);
    retain(
        catalogue,
        gameplay_predecessors().chain(native_gameplay_predecessors()),
        prior,
    );
    if let Some(hash) = prior {
        let predecessors = catalogue
            .predecessors
            .entry(TIBIA_TALES.into())
            .or_default();
        if !predecessors
            .iter()
            .any(|predecessor| predecessor.hash == hash)
        {
            predecessors.push(NpcDefinitionPredecessor {
                hash,
                defaults: Default::default(),
            });
        }
    }
    retain_npc_snapshot_predecessors(catalogue);
    retain_troll_sabotage_pre_npc_defaults(catalogue);
}

// Troll Sabotage world callbacks extend the definition before its NPC programme is
// lowered, so the published pre-NPC save keeps that programme's absent-track defaults.
fn retain_troll_sabotage_pre_npc_defaults(catalogue: &mut QuestStateCatalogue) {
    const QUEST: &str = "oteryn:quest.troll_sabotage_quest";
    let Some((_, defaults)) = catalogue.npc_legacy.get(QUEST).cloned() else {
        return;
    };
    if let Some(entry) = catalogue.predecessors.get_mut(QUEST).and_then(|entries| {
        entries
            .iter_mut()
            .find(|entry| entry.hash == TROLL_SABOTAGE_PRE_NPC)
    }) {
        entry.defaults = defaults;
    }
}

pub(super) fn retain_authored_predecessors(catalogue: &mut QuestStateCatalogue) {
    retain(catalogue, authored_gameplay_predecessors(), None);
}

/// These bindings only add tracks and transitions. Preserve the definition of
/// each quest before those additions so characters already on the route can continue.
pub(super) fn retain_quest_slice_predecessors(catalogue: &mut QuestStateCatalogue) {
    for slice in &tables().quest_slices {
        let quest = slice.quest.as_str();
        let (added_tracks, added_transitions) = (&slice.added_tracks, &slice.added_transitions);
        if !added_transitions
            .iter()
            .all(|key| catalogue.transition(key).is_some())
        {
            continue;
        }
        let tracks = catalogue
            .tracks
            .iter()
            .filter(|(key, track)| track.quest == quest && !added_tracks.contains(key))
            .map(|(key, track)| (key.clone(), track.clone()))
            .collect();
        let transitions = catalogue
            .transitions
            .iter()
            .filter(|(key, transition)| {
                transition.quest == quest && !added_transitions.contains(key)
            })
            .map(|(key, transition)| (key.clone(), transition.clone()))
            .collect();
        let hash = published_hash(quest, super::definition_hash(quest, &tracks, &transitions));
        catalogue
            .predecessors
            .entry(quest.into())
            .or_default()
            .push(NpcDefinitionPredecessor {
                hash,
                defaults: tracks
                    .into_values()
                    .map(|track| (track.key, track.initial))
                    .collect(),
            });
    }
}

// Strip only the Firewalker journey additions when reconstructing railway-era saves.
fn beregar_before_journey(catalogue: &QuestStateCatalogue) -> DefinitionHash {
    const QUEST: &str = "oteryn:quest.the_hidden_city_of_beregar_quest";
    let tracks = catalogue
        .tracks
        .iter()
        .filter(|(key, track)| {
            track.quest == QUEST
                && !matches!(
                    key.rsplit('/').next(),
                    Some(
                        "pythius_defeated"
                            | "pythius_dungeon"
                            | "pythius_fight"
                            | "pythius_portal_open"
                    )
                )
        })
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, transition)| {
            transition.quest == QUEST
                && !key.starts_with("oteryn:quest-callback/beregar/")
                && key.as_str() != "oteryn:quest-transition/native-kills/beregar/pythius"
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    super::definition_hash(QUEST, &tracks, &transitions)
}

fn retain(
    catalogue: &mut QuestStateCatalogue,
    pins: impl IntoIterator<Item = GameplayPredecessors>,
    tibia_tales_prior: Option<DefinitionHash>,
) {
    let before_fountain = tibia_tales_before_fountain(catalogue);
    if let Some(hash) = before_fountain {
        let predecessors = catalogue
            .predecessors
            .entry(super::lions_rock::QUEST.into())
            .or_default();
        if !predecessors.iter().any(|entry| entry.hash == hash) {
            predecessors.push(NpcDefinitionPredecessor {
                hash,
                defaults: Default::default(),
            });
        }
    }
    for (quest, current, previous) in pins {
        let active = catalogue.definition_hash(quest);
        let active = if quest == super::lions_rock::QUEST {
            before_fountain.or(active)
        } else {
            active
        };
        let beregar_extension = quest == "oteryn:quest.the_hidden_city_of_beregar_quest"
            && catalogue
                .transition("oteryn:quest-transition/native-kills/beregar/pythius")
                .is_some()
            && beregar_before_journey(catalogue) == current;
        if is_successor(quest, current, active)
            || beregar_extension
            || (quest == TIBIA_TALES
                && tibia_tales_prior.is_some_and(|prior| is_successor(quest, current, Some(prior))))
        {
            let unit_pin = (beregar_extension
                || is_content_train_successor(quest, current, active))
            .then_some(current);
            // A save written on an earlier train successor of the same unit pin
            // (the staging definition before this train) stays accepted.
            let earlier_trains = content_train_successors()
                .filter(|&(owner, unit, train)| {
                    unit_pin.is_some() && owner == quest && unit == current && active != Some(train)
                })
                .map(|(_, _, train)| train);
            let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
            for hash in previous
                .iter()
                .copied()
                .chain(unit_pin)
                .chain(earlier_trains)
            {
                if !predecessors
                    .iter()
                    .any(|predecessor| predecessor.hash == hash)
                {
                    predecessors.push(NpcDefinitionPredecessor {
                        hash,
                        defaults: Default::default(),
                    });
                }
            }
        }
    }
}

pub(super) fn retain_hunt_and_wrath_predecessors(catalogue: &mut QuestStateCatalogue) {
    retain(catalogue, hunt_wrath_predecessors(), None);
    retain(catalogue, token_exchange_predecessors(), None);
}

pub(super) fn retain_daily_predecessors(catalogue: &mut QuestStateCatalogue) {
    retain(catalogue, daily_predecessors(), None);

    // Preserve each pre-NPC catalogue's absent-track values. The listed tracks
    // first appeared after the saved definition (origin/main, e2750951 or 6ed77c6).
    for row in &tables().daily_npc {
        let quest = row.quest.as_str();
        if catalogue.definition_hash(quest) != Some(row.active) {
            continue;
        }
        let Some((_, source_defaults)) = catalogue
            .npc_legacy
            .get(quest)
            .filter(|(pin, _)| *pin == row.current_npc)
        else {
            continue;
        };
        let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
        if predecessors.iter().all(|entry| entry.hash != row.previous) {
            let mut defaults = source_defaults.clone();
            for track in &row.added_tracks {
                defaults.remove(track);
            }
            predecessors.push(NpcDefinitionPredecessor {
                hash: row.previous,
                defaults,
            });
        }
    }
}

/// The active hash, with Tibia Tales judged by its definition before the fountain clock.
fn active_before_fountain(catalogue: &QuestStateCatalogue, quest: &str) -> Option<DefinitionHash> {
    let active = catalogue.definition_hash(quest);
    if quest == super::lions_rock::QUEST {
        tibia_tales_before_fountain(catalogue).or(active)
    } else {
        active
    }
}

/// Only the two admitted source transitions and their new clock were added; the
/// hidden-threats additions are stripped as well.
fn tibia_tales_before_fountain(catalogue: &QuestStateCatalogue) -> Option<DefinitionHash> {
    use super::lions_rock::{FOUNTAIN_CLOCK, FOUNTAIN_TRANSITIONS, QUEST};
    catalogue.track(FOUNTAIN_CLOCK)?;
    if FOUNTAIN_TRANSITIONS
        .iter()
        .any(|key| catalogue.transition(key).is_none())
        || catalogue.hashes.get(QUEST).copied()
            != Some(super::definition_hash(
                QUEST,
                &catalogue.tracks,
                &catalogue.transitions,
            ))
    {
        return None;
    }
    let tracks = catalogue
        .tracks
        .iter()
        .filter(|(key, track)| track.quest == QUEST && !is_tibia_tales_addition_track(key))
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, transition)| {
            transition.quest == QUEST && !is_tibia_tales_addition_transition(key)
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    let previous = super::definition_hash(QUEST, &tracks, &transitions);
    Some(published_hash(QUEST, previous))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{loader, npc_rules};

    const BIGFOOT: &str = "oteryn:quest.bigfoot_s_burden_quest";
    const BIGFOOT_CRYSTAL_PACKAGES: &str =
        "oteryn:quest-progress/bigfoot-daily/crystal-packages-opened";
    const DANGEROUS_DEPTHS: &str = "oteryn:quest.dangerous_depths_quest";
    // Origin/staging 831da7fde1, before the Zalamon opening dropped its Premium gate.
    const WRATH_BEFORE_ZALAMON_PREMIUM: DefinitionHash =
        hash(b"256a27adb0005f131a32656c35fe4f4fc5fb84fc24bf0480d122c6ea76edaa8d");

    const GRAVE_DANGER_PRE_ZELOS: DefinitionHash =
        hash(b"9f3e5b1cb514d0aa4c8b475fd041fc61910791a53da2ce3ebd1cc80c9d31d2ab");
    const HERO_OF_RATHLETON_PRE_NPC: DefinitionHash =
        hash(b"cab96523f101dda9dea22ea0b0c6b3a88054c5c5f71949e5f93f205fac1495f6");
    const HERO_OF_RATHLETON_BEFORE_REWARD_CORRECTION: DefinitionHash =
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38");
    // Hero of Rathleton after the quest repair batch, measured with
    // load_embedded_quest_state.
    const HERO_OF_RATHLETON_AFTER_QUEST_REPAIR: DefinitionHash =
        hash(b"c3cb2301c79d853059618e316afca5d72baf7ead76090cd1fb0c1e25b4c70c61");
    const OUTFITS_BEFORE_SHAMAN_ADDONS: DefinitionHash =
        hash(b"a9f70bb9fb2d498c4b82ff905d5b51dc774eb99e51d4701d651971dc15fb5831");
    // Outfits after the quest repair batch, measured with load_embedded_quest_state.
    const OUTFITS_AFTER_QUEST_REPAIR: DefinitionHash =
        hash(b"60d3e5715863b2cc4dd04a4d8c8c5615731035a8a6c3571ef52e6a9c566fc056");
    const NEW_FRONTIER_SOURCE_PIN: DefinitionHash =
        hash(b"e947f2485cdf2c3094ba301e71369a208d98b017d08aef8e727705a992b6f0be");
    // The Mortal Combat arena sequence follows the authored passage pin.
    const NEW_FRONTIER_AUTHORED_PIN: DefinitionHash =
        hash(b"56e5e990d1691edac9b156855775e00c1fef5d3cb4fd0292e0bef6169ce9b35e");
    // Before the Mission 8 Ztiss and Mission 10 Chrak and Ongulf writers.
    const NEW_FRONTIER_PRE_HORIZONS_PIN: DefinitionHash =
        hash(b"681e73c68604d4488d59e5b6007e1db4aa297a234a7820b9b1d6bbe79f517407");
    // q115 train 2 adds the Horizons offer and reward route after the arena sequence.
    const NEW_FRONTIER_TRAIN2_PIN: DefinitionHash =
        hash(b"56e5e990d1691edac9b156855775e00c1fef5d3cb4fd0292e0bef6169ce9b35e");
    const NEW_FRONTIER_PRE_ARENA_PIN: DefinitionHash =
        hash(b"01379af8fd71e9cd2d6fcdc60ded0350a0e24dac00136fa09a5a736d8eab6963");
    // Measured on q115 train 2 merged with origin/staging 06e9e18eed.
    const NEW_FRONTIER_NATIVE_PIN: DefinitionHash =
        hash(b"bf0e2174f7fc88a14bc30274b1fb20fbffa3f0acad041dd400831a09e12cd775");
    // New Frontier after the quest repair batch, measured from the authored and native loaders.
    const NEW_FRONTIER_REPAIR_PIN: DefinitionHash =
        hash(b"d9c20f7bce0911a5c6b30de3e31bc82835d0a4a440dafe527adefec0d4cea305");
    const NEW_FRONTIER_REPAIR_NATIVE_PIN: DefinitionHash =
        hash(b"adcad37fd53ec8864e585a2acdf52696afddc6279811a2265acdfc61a252f4c3");
    const BEWITCHED_BEFORE_INGREDIENTS: DefinitionHash =
        hash(b"74459527d0040318a2e0000f68e11ab4e6ca4a3acc0131eaac63fdb32ab2aebf");
    // origin/staging 5e34835c38 pins of the quests whose definitions q115 train 5 changes,
    // measured from the embedded loader on that commit.
    const FURY_GATES_BEFORE_SEAL_ACTION: DefinitionHash =
        hash(b"a0d05fbfdee91caf99662ef4218167f6832dba6e0fd400ab489f2c89e0207206");
    const PODZILLA_BEFORE_GUNTHER_ACCEPT: DefinitionHash =
        hash(b"d9f6edd297c0abf6a792c4db5b9c7883d3c29227693cc8aadfd1eafba2d67bbc");
    const SECRET_SERVICE_BEFORE_TBI: DefinitionHash =
        hash(b"bf39ff14b98c9ba157c47d74940de4734b73ce2bab4994772820fa4bedf089a7");

    const ASURA_PALACE: &str = "oteryn:quest.authored.asura_palace_quest";
    // The three-chamber Asura Palace pin; captured from the reviewed package loader.
    const ASURA_THREE_CHAMBER_PIN: DefinitionHash =
        hash(b"7d2ff46451588dd3ff2352c5db743480e1511730cce8c4ffcdf10f716a1d7caa");

    fn asura_three_chamber_defaults() -> Result<std::collections::BTreeMap<String, i64>, String> {
        let snapshot: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/authoring/asura-palace-predecessor.json"
        ))
        .map_err(|error| error.to_string())?;
        let quest = &snapshot["quests"][0];
        assert_eq!(quest["quest"], ASURA_PALACE);
        quest["tracks"]
            .as_array()
            .ok_or("Asura snapshot tracks")?
            .iter()
            .map(|track| {
                Ok((
                    track["key"].as_str().ok_or("track key")?.to_owned(),
                    track["initial"].as_i64().ok_or("track initial")?,
                ))
            })
            .collect()
    }

    const PINS_NAME: &str = "r4_pins_test.json";

    fn pin_document(rows: &[serde_json::Value]) -> String {
        serde_json::json!({"schema": 1, "rows": rows}).to_string()
    }

    fn pin_row() -> serde_json::Value {
        serde_json::json!({
            "kind": "gameplay",
            "quest": "oteryn:quest.black_knight_quest",
            "current": "a".repeat(64),
            "previous": ["b".repeat(64)],
            "note": "measured"
        })
    }

    #[test]
    fn invalid_pin_documents_are_refused_with_their_file_name() -> Result<(), String> {
        parse(&[(PINS_NAME, &pin_document(&[pin_row()]))])?;
        let changed = |field: &str, value: serde_json::Value| {
            let mut row = pin_row();
            row[field] = value;
            row
        };
        for rows in [
            vec![],
            vec![changed("current", "a".repeat(63).into())],
            vec![changed("current", "A".repeat(64).into())],
            vec![changed("previous", serde_json::json!(["g".repeat(64)]))],
            vec![changed("previous", serde_json::json!([]))],
            vec![changed("quest", "oteryn:item.sword".into())],
            vec![changed("sha256", "00".into())],
            vec![changed("kind", "unknown".into())],
            vec![pin_row(), pin_row()],
            vec![pin_row(), changed("note", "measured again".into())],
        ] {
            let text = pin_document(&rows);
            let error = parse(&[(PINS_NAME, &text)])
                .err()
                .ok_or_else(|| format!("accepted {text}"))?;
            assert!(error.starts_with(PINS_NAME), "{error}");
        }
        let text = pin_document(&[pin_row()]);
        let error = parse(&[("r4_first.json", &text), (PINS_NAME, &text)])
            .err()
            .ok_or("accepted one row in two files")?;
        assert!(error.starts_with(PINS_NAME), "{error}");
        Ok(())
    }

    #[test]
    fn invalid_slice_and_daily_rows_are_refused_with_their_file_name() -> Result<(), String> {
        let slice = serde_json::json!({
            "kind": "quest_slice",
            "quest": "oteryn:quest.black_knight_quest",
            "added_tracks": [],
            "added_transitions": ["oteryn:quest-reward/black-knight"]
        });
        let daily = serde_json::json!({
            "kind": "daily_npc",
            "quest": "oteryn:quest.black_knight_quest",
            "active": "a".repeat(64),
            "current_npc": "b".repeat(64),
            "previous": "c".repeat(64),
            "added_tracks": ["oteryn:quest-progress/black-knight"]
        });
        parse(&[(PINS_NAME, &pin_document(&[slice.clone(), daily.clone()]))])?;
        let changed = |row: &serde_json::Value, field: &str, value: serde_json::Value| {
            let mut row = row.clone();
            row[field] = value;
            row
        };
        for rows in [
            vec![changed(&slice, "added_transitions", serde_json::json!([]))],
            vec![changed(
                &slice,
                "added_tracks",
                serde_json::json!(["oteryn:quest.black_knight_quest"]),
            )],
            vec![changed(
                &slice,
                "added_transitions",
                serde_json::json!(["oteryn:item.sword"]),
            )],
            vec![changed(&slice, "tracks", serde_json::json!([]))],
            vec![changed(&daily, "previous", "c".repeat(63).into())],
            vec![changed(
                &daily,
                "added_tracks",
                serde_json::json!([
                    "oteryn:quest-progress/black-knight",
                    "oteryn:quest-progress/black-knight"
                ]),
            )],
            vec![daily.clone(), daily],
        ] {
            let text = pin_document(&rows);
            let error = parse(&[(PINS_NAME, &text)])
                .err()
                .ok_or_else(|| format!("accepted {text}"))?;
            assert!(error.starts_with(PINS_NAME), "{error}");
        }
        Ok(())
    }

    #[test]
    fn a_second_file_appends_its_pin_rows() -> Result<(), String> {
        let mut second = pin_row();
        second["current"] = "c".repeat(64).into();
        let tables = parse(&[
            ("r4_first.json", &pin_document(&[pin_row()])),
            (PINS_NAME, &pin_document(&[second])),
        ])?;
        let current: Vec<_> = tables.gameplay.iter().map(|row| row.1).collect();
        assert_eq!(current, [[0xaa; 32], [0xcc; 32]]);
        Ok(())
    }

    // The other tests iterate these tables, so an empty one would prove nothing.
    #[test]
    fn every_shipped_pin_table_has_rows() -> Result<(), String> {
        check()?;
        for rows in [
            citation_refreshes().count(),
            gameplay_predecessors().count(),
            native_gameplay_predecessors().count(),
            authored_gameplay_predecessors().count(),
            daily_predecessors().count(),
            token_exchange_predecessors().count(),
            hunt_wrath_predecessors().count(),
            tables().quest_slices.len(),
            tables().daily_npc.len(),
            content_train_successors().count(),
            npc_snapshot_predecessors().count(),
            source_route_predecessors().count(),
        ] {
            assert_ne!(rows, 0);
        }
        Ok(())
    }

    #[test]
    fn plan_citations_normalize_only_the_known_digest_and_source() {
        let known = "canonical:content/quests/definitions/quests-00000-00099.json:1#quest:sha256:";
        let other = "canonical:content/quests/definitions/quests-00300-00351.json:1#quest:sha256:";
        let refreshed = "fa447fc76c3dcb81f9b7da83bfaa926588a132c79d603dcc8500786053a4e6f6";
        let published = "aa7c8f0615324ce8dbbdbeba70f8452bd008b3ea67758ca859a3ee5627d43dbd";
        let mut citations = [
            format!("{known}{refreshed}"),
            format!("{known}{published}"),
            format!("{other}{refreshed}"),
        ];
        preserve_plan_citations(&mut citations);
        assert_eq!(
            citations,
            [
                format!("{known}{published}"),
                format!("{known}{published}"),
                format!("{other}{refreshed}"),
            ]
        );
    }

    #[test]
    fn iceberg_raid_journey_allows_the_staging_survey_save() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let quest = "oteryn:quest.authored.chakoya_iceberg_mini_world_change";
        let (_, _, previous) = gameplay_predecessors()
            .chain(authored_gameplay_predecessors())
            .find(|row| row.0 == quest && state.catalogue().definition_hash(quest) == Some(row.1))
            .ok_or("current Chakoya Iceberg row")?;
        // dcc9003ce8ad is the staging survey pin.
        let staging = hash(b"dcc9003ce8adaa91ab3c64f09d851ad985a939736cee59f41af9d89340d9c8e4");
        for pin in previous.iter().chain([&staging]) {
            assert!(npc_rules::legacy_defaults(state.catalogue(), quest, pin).is_some());
        }
        Ok(())
    }

    // Every quest whose definition q115 train 5 changes, with its origin/staging
    // 5e34835c38 pin. An unfinished save on that pin must stay writable.
    #[test]
    fn q115_train5_keeps_every_staging_save_it_changes() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        for (quest, staging) in [
            (
                "oteryn:quest.authored.bewitched",
                BEWITCHED_BEFORE_INGREDIENTS,
            ),
            (
                "oteryn:quest.authored.podzilla_quest",
                PODZILLA_BEFORE_GUNTHER_ACCEPT,
            ),
            (
                "oteryn:quest.berserk_potion_quest",
                hash(b"bd1eefb96d02b79b52d3e9f22fa278af0e2c4500afb77d7c8e0ce4034d3374c3"),
            ),
            (
                "oteryn:quest.frost_dragon_quest",
                hash(b"32f4c651d38548cbe54d517d49687d552c6c603426937fb1b116c0cad069f179"),
            ),
            (
                "oteryn:quest.fury_gates_mini_world_change",
                FURY_GATES_BEFORE_SEAL_ACTION,
            ),
            (
                "oteryn:quest.secret_service_quest",
                SECRET_SERVICE_BEFORE_TBI,
            ),
            (
                "oteryn:quest.the_new_frontier_quest",
                NEW_FRONTIER_TRAIN2_PIN,
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(staging), "{quest}");
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &staging).is_some(),
                "{quest} refuses its staging save"
            );
        }
        Ok(())
    }

    // Every quest whose definition q115 train 6 changes, with its pin on staging
    // 8c78f7e402 before train 6 (measured with quest_definition_hashes). An unfinished
    // save on that pin must stay writable.
    #[test]
    fn q115_train6_keeps_every_staging_save_it_changes() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        for (quest, staging) in [
            (
                "oteryn:quest.berserker_treasure_quest",
                hash(b"1b148e12e46b0b5bfb01302b4ef4a73bfe2631efe8f2ffa94ac054a5cf1b8e43"),
            ),
            (
                "oteryn:quest.black_knight_quest",
                hash(b"41c65cd335036b76c2f350b0bd8cc0c2be8a58caf939fa71f07da1c482c9aba7"),
            ),
            (
                "oteryn:quest.fire_feathered_native",
                hash(b"2f35e50eaed05b1c97321116b1127110be0b1ac4417f644d215f042475f8bdd2"),
            ),
            (
                "oteryn:quest.makeshift_warrior_outfits_quest",
                hash(b"28b40fdb11cb356d5ff6eb2cbaa002c8e2e5297e4a612154699e1777a7be4725"),
            ),
            (
                "oteryn:quest.what_a_foolish_quest",
                hash(b"aac6f37be0dff0e8d60321d043d09fc82b3553b76ba6eaee94aff096f3649850"),
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(staging), "{quest}");
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &staging).is_some(),
                "{quest} refuses its staging save"
            );
        }
        Ok(())
    }

    #[test]
    fn review_batch_loads_merge_base_quest_saves() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        // Active production definitions captured on e2750951 and 6ed77c6.
        let saved = [
            (
                "oteryn:quest.bigfoot_s_burden_quest",
                hash(b"5ec0c3c6eb10e5876e39fd742b9fa39905980b2d81cea8077116aef91f873258"),
            ),
            (
                "oteryn:quest.dangerous_depths_quest",
                hash(b"b19e1d3f99ecdaf123501f7ba3a54ca184be811b7e4e6a9f8c6f3307f32a0acb"),
            ),
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"2d9c2d53f7ad233d907fd87905dd9686aa5ba0c7b170e9a365b9ec056cec4a4a"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"eec799aef21078c75e2e7ffaabab6e71f8c59f9310d376854f9bbe9ab57ddab5"),
            ),
            (
                "oteryn:quest.rift_warrior_outfits_quest",
                hash(b"c78651384e378afe5e740ecccbbd20354a80c4baf1abf6190fae1d21247c1a94"),
            ),
            (
                "oteryn:quest.spike_task",
                hash(b"056a2e30ee5ff71b52331a31967a02804df035b2f8b0befe321d8869809829bb"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"2956758279011af614d2ef72d62625dfa7532a8788fdc04ac9d9bbbf46c48e86"),
            ),
            (
                "oteryn:quest.bigfoot_s_burden_quest",
                hash(b"91fe6ba3798095b75eed90c90ed2db0985dae1549dd4923ccc53d070f31fe542"),
            ),
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"697aa47c5147077c4931644597aefe3ef96698212b6e1f4c84143d90d32a9592"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"4a317ee678707134f01b13b2bd781e299c7d781df6bb6efb644259f7b62085d3"),
            ),
            (
                "oteryn:quest.present_quest",
                hash(b"5d491ab6c563697f5d5318b0b9c3464878c505c7cb10c7a9f116cc712bddc859"),
            ),
            (
                "oteryn:quest.rift_warrior_outfits_quest",
                hash(b"2bea7fe1165bfca2838ecf0913dee9dbbe253b05e001f367ae19944a020abc49"),
            ),
            (
                "oteryn:quest.vampire_hunter_quest",
                hash(b"1c364b5af97b6e6a9bea86be0e9bed30a8778c234e49af4bf81d23977950931e"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"1b0477703b4e5b6a3b0d31fbbc06f4c3f466db6f41cbca8d10d5935408eb0ea8"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"542b939eb16b9ce3692470efa448e7a90e5dfc3e409061960aa894cb90fd3ba6"),
            ),
        ];
        let mut refused = Vec::new();
        for (quest, stored_hash) in saved {
            if catalogue.definition_hash(quest) != Some(stored_hash)
                && npc_rules::legacy_defaults(catalogue, quest, &stored_hash).is_none()
            {
                refused.push(quest);
            }
        }
        assert!(refused.is_empty(), "merge-base saves refused: {refused:?}");
        Ok(())
    }

    #[test]
    fn daily_bindings_retain_historical_npc_defaults_once() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let mut catalogue = loaded.catalogue().clone();
        let before = catalogue.predecessors.clone();
        retain_daily_predecessors(&mut catalogue);
        assert_eq!(catalogue.predecessors, before);

        for (quest, pin, added_track) in [
            (
                BIGFOOT,
                hash(b"f4aea058bd9f28e4c1f12b44413cc4f37ad6ad8488246bc66626f8d7b497ddc8"),
                Some(BIGFOOT_CRYSTAL_PACKAGES),
            ),
            (
                DANGEROUS_DEPTHS,
                hash(b"b40749d3d6b71955c959b55b17a6041183beb23d80ac97e6ce96a5997ea25722"),
                None,
            ),
        ] {
            let (_, current) = catalogue
                .npc_legacy
                .get(quest)
                .ok_or("daily NPC defaults")?;
            let actual = npc_rules::legacy_defaults(&catalogue, quest, &pin)
                .ok_or("historical daily NPC defaults")?;
            let mut expected = current.clone();
            if let Some(track) = added_track {
                assert_eq!(expected.remove(track), Some(0));
            }
            assert_eq!(actual, &expected);
        }
        Ok(())
    }

    #[test]
    fn token_exchanges_keep_unfinished_published_saves_readable() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let mut rejected = Vec::new();
        for (quest, published) in [
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"f68593b143c5de45970b3a2375e9264d9781bc7968f59cc67c218b4e66cd05b3"),
            ),
            (
                "oteryn:quest.rift_warrior_outfits_quest",
                hash(b"c78651384e378afe5e740ecccbbd20354a80c4baf1abf6190fae1d21247c1a94"),
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(published));
            if npc_rules::legacy_defaults(catalogue, quest, &published).is_none() {
                rejected.push(quest);
            }
        }
        assert!(rejected.is_empty(), "published saves refused: {rejected:?}");
        Ok(())
    }
    #[test]
    fn hunting_and_wrath_loaders_accept_published_saves() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for (quest, predecessor) in [
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"eec799aef21078c75e2e7ffaabab6e71f8c59f9310d376854f9bbe9ab57ddab5"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"a7f389a365008c76a903abdf77166d015d73d5824067df9b08a83d89d00d06c2"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"c52fbe6ca8b4f44b34216ac7f1b1220cf101d4af00d8991fa45cabe4847a3294"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"2956758279011af614d2ef72d62625dfa7532a8788fdc04ac9d9bbbf46c48e86"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"58e9e5d6281350894a50b1903b1bce8e3bcc0c8f67d20407f7ef73ae8313a7cf"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                WRATH_BEFORE_ZALAMON_PREMIUM,
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(predecessor));
            let defaults = npc_rules::legacy_defaults(catalogue, quest, &predecessor)
                .ok_or("published predecessor missing")?;
            assert!(defaults.is_empty());
        }
        Ok(())
    }

    #[test]
    fn dragon_corpse_accepts_the_published_cave_pin() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let (quest, saved) = DRAGON_CORPSE_PREDECESSOR;
        assert_ne!(catalogue.definition_hash(quest), Some(saved));
        assert!(npc_rules::legacy_defaults(catalogue, quest, &saved).is_some());
        Ok(())
    }

    #[test]
    fn nomads_land_accepts_main_save_under_the_composed_tibia_tales_pin() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let mut catalogue = loaded.catalogue().clone();
        let quest = "oteryn:quest.tibia_tales";
        let main = hash(b"8d75517e41359a25abea653c8fd44fa5b4d2768c1470d9acaa9442b73f543065");
        assert_eq!(
            tibia_tales_before_fountain(&catalogue),
            Some(TIBIA_TALES_AFTER_QUEST_REPAIR)
        );
        // Both reconstructions strip both addition sets; Lions Rock stays admitted below.
        assert_eq!(
            before_hidden_threats(&catalogue),
            Some(TIBIA_TALES_AFTER_QUEST_REPAIR)
        );
        assert!(
            npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                .is_some()
        );
        assert!(
            npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                .is_some()
        );
        assert!(npc_rules::legacy_defaults(&catalogue, quest, &main).is_some());
        for (successor, accepted) in [
            (TIBIA_TALES_TRAIN_SUCCESSOR, true),
            (TIBIA_TALES_WITHOUT_ARITO_REFERRAL, true),
            (TIBIA_TALES_WITH_LIONS_ROCK, true),
            (TIBIA_TALES_WITH_ARITO_ENTRANCE, true),
            (TIBIA_TALES_WITH_PHYSICAL_JOURNEYS, true),
            (TIBIA_TALES_WITH_ARITOS_TASK, true),
            (TIBIA_TALES_AFTER_QUEST_AUDIT, true),
            (TIBIA_TALES_AFTER_QUEST_REPAIR, true),
            ([0x5a; 32], false),
        ] {
            catalogue.predecessors.remove(quest);
            catalogue.hashes.insert(quest.into(), successor);
            retain_predecessors(&mut catalogue);
            assert_eq!(
                npc_rules::legacy_defaults(&catalogue, quest, &main).is_some(),
                accepted
            );
            assert_eq!(
                npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_TRAIN_SUCCESSOR)
                    .is_some(),
                matches!(
                    successor,
                    TIBIA_TALES_WITHOUT_ARITO_REFERRAL
                        | TIBIA_TALES_WITH_LIONS_ROCK
                        | TIBIA_TALES_WITH_ARITO_ENTRANCE
                        | TIBIA_TALES_WITH_PHYSICAL_JOURNEYS
                        | TIBIA_TALES_WITH_ARITOS_TASK
                        | TIBIA_TALES_AFTER_QUEST_AUDIT
                        | TIBIA_TALES_AFTER_QUEST_REPAIR
                )
            );
            assert_eq!(
                npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                    .is_some(),
                matches!(
                    successor,
                    TIBIA_TALES_WITH_LIONS_ROCK
                        | TIBIA_TALES_WITH_ARITO_ENTRANCE
                        | TIBIA_TALES_WITH_PHYSICAL_JOURNEYS
                        | TIBIA_TALES_WITH_ARITOS_TASK
                        | TIBIA_TALES_AFTER_QUEST_AUDIT
                        | TIBIA_TALES_AFTER_QUEST_REPAIR
                )
            );
        }
        Ok(())
    }

    #[test]
    fn package_accepts_main_grave_danger_pin_as_predecessor() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let grave = "oteryn:quest.grave_danger_quest";
        let main = hash(b"9f3e5b1cb514d0aa4c8b475fd041fc61910791a53da2ce3ebd1cc80c9d31d2ab");
        assert_ne!(catalogue.definition_hash(grave), Some(main));
        let defaults = catalogue
            .declared_tracks()
            .filter(|track| track.quest == grave)
            .map(|track| (track.key.clone(), track.initial))
            .collect();
        assert_eq!(
            npc_rules::legacy_defaults(catalogue, grave, &main),
            Some(&defaults)
        );
        assert!(
            npc_rules::legacy_defaults(
                catalogue,
                grave,
                &hash(b"5054575cd55c76480522bdc31bab711873fc7dd859b3832d4bcacbeeede0259e"),
            )
            .is_some()
        );
        Ok(())
    }

    #[test]
    fn hero_of_rathleton_retains_the_pre_npc_defaults() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.hero_of_rathleton_quest";
        let pre_npc = npc_rules::legacy_definition_hash(catalogue, quest).ok_or(quest)?;
        let expected = [
            ("chosen-source/hero_of_rathleton_quest/s1", 0),
            ("chosen-source/hero_of_rathleton_quest/s1/visited/entry", 0),
            ("chosen-source/hero_of_rathleton_quest/s2", 0),
            ("chosen-source/hero_of_rathleton_quest/s3", 0),
            ("chosen-source/hero_of_rathleton_quest/s3/visited/entry", 0),
            ("hero_rathleton/access_door", 0),
            // The NPC programme declares the shortcut flags; like the source, unset is -1.
            ("hero_rathleton/access_teleport1", -1),
            ("hero_rathleton/access_teleport2", -1),
            ("hero_rathleton/access_teleport3", -1),
            ("questpc7/hero/constructs", -1),
            ("questpc7/hero/maxxen", -1),
            ("questpc7/hero/programme", -1),
            ("questpc7/hero/shared-trials", -1),
            ("storage/24850", 0),
        ]
        .into_iter()
        .map(|(track, value)| (format!("oteryn:quest-progress/{track}"), value))
        .collect();
        for pin in [pre_npc, HERO_OF_RATHLETON_PRE_NPC] {
            assert_eq!(
                npc_rules::legacy_defaults(catalogue, quest, &pin),
                Some(&expected)
            );
        }
        Ok(())
    }

    #[test]
    fn source_routes_keep_exact_main_quest_pins() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        assert!(source_route_predecessors().any(|row| row == DRAGON_CORPSE_PREDECESSOR));
        for (quest, saved) in source_route_predecessors() {
            let current = catalogue.definition_hash(quest).ok_or(quest)?;
            if current != saved {
                assert!(
                    npc_rules::legacy_defaults(catalogue, quest, &saved).is_some(),
                    "{quest}"
                );
            }
            let mut unrelated = saved;
            unrelated[0] ^= 1;
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &unrelated).is_none(),
                "{quest}"
            );
        }
        Ok(())
    }

    #[test]
    fn brotherhood_preserves_the_definition_for_existing_death_dealers() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let quest = "oteryn:quest.brotherhood_outfits_quest";
        let previous = BROTHERHOOD_BEFORE_DREAD_LORD;
        assert_ne!(loaded.catalogue().definition_hash(quest), Some(previous));
        let defaults = npc_rules::legacy_defaults(loaded.catalogue(), quest, &previous)
            .ok_or("published Brotherhood definition is no longer admitted")?;
        assert_eq!(
            defaults.get("oteryn:quest-progress/quest/u7_9/brotherhood_outfits/door"),
            Some(&0)
        );
        Ok(())
    }

    #[test]
    fn donor_quest_saved_voodoo_and_venore_pins_remain_admitted() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for (quest, predecessor) in [
            (
                "oteryn:quest.authored.venore_daily_tasks_quest",
                hash(b"ef8a4b6d2a00bac0fe4ac8db70d91b81ce31bc68c27924539079714bbdbe15e3"),
            ),
            (
                "oteryn:quest.authored.voodoo_doll_quest",
                hash(b"99642b43c08d8bba83b6eac982a1a0da4fd67c054dad406fd473c1645bb78721"),
            ),
        ] {
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &predecessor).is_some(),
                "source-era progress at the requested base must remain admitted: {quest}"
            );
        }
        Ok(())
    }

    #[test]
    fn new_frontier_native_and_authored_routes_keep_saved_progress() -> Result<(), String> {
        let quest = "oteryn:quest.the_new_frontier_quest";
        let native = loader::lower_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let native = native.catalogue();
        assert_eq!(
            native.definition_hash(quest),
            Some(NEW_FRONTIER_REPAIR_NATIVE_PIN)
        );
        let (_, native_pin, _) = native_gameplay_predecessors()
            .next()
            .ok_or("native New Frontier row")?;
        for pin in [
            NEW_FRONTIER_NATIVE_PIN,
            NEW_FRONTIER_SOURCE_PIN,
            native_pin,
            hash(b"814bc54103a2a42287b0518b2d56cdf2b319945eb0226f083c72b880866cacd0"),
        ] {
            assert!(npc_rules::legacy_defaults(native, quest, &pin).is_some());
        }
        let authored =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let authored = authored.catalogue();
        assert_eq!(
            authored.definition_hash(quest),
            Some(NEW_FRONTIER_REPAIR_PIN)
        );
        for pin in [
            NEW_FRONTIER_AUTHORED_PIN,
            NEW_FRONTIER_PRE_HORIZONS_PIN,
            NEW_FRONTIER_PRE_ARENA_PIN,
        ] {
            assert!(npc_rules::legacy_defaults(authored, quest, &pin).is_some());
        }
        Ok(())
    }

    #[test]
    fn reviewed_package_keeps_exact_published_definition_pins() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();

        // A daily or authored unit can be superseded only by a single terminal
        // train pin that explicitly names the unit as a gameplay predecessor.
        let published_unit = |quest: &str, unit: DefinitionHash| {
            let mut trains = content_train_successors()
                .filter(|&(owner, from, _)| owner == quest && from == unit)
                .map(|(_, _, train)| train)
                .filter(|train| {
                    !content_train_successors()
                        .any(|(owner, from, _)| owner == quest && from == *train)
                });
            let Some(train) = trains.next() else {
                return unit;
            };
            assert!(trains.next().is_none(), "{quest}");
            assert!(
                gameplay_predecessors().any(|(owner, current, previous)| {
                    owner == quest && current == train && previous.contains(&unit)
                }),
                "{quest}"
            );
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &unit).is_some(),
                "{quest}"
            );
            train
        };
        for (quest, current, previous) in daily_predecessors() {
            assert_eq!(
                catalogue.definition_hash(quest),
                Some(published_unit(quest, current)),
                "{quest}"
            );
            for pin in previous {
                assert_eq!(
                    npc_rules::legacy_defaults(catalogue, quest, pin),
                    Some(&Default::default()),
                    "{quest}"
                );
            }
        }
        for (quest, refreshed, published) in citation_refreshes() {
            let active = catalogue.definition_hash(quest);
            if active != Some(published)
                && (quest == "oteryn:quest.grave_danger_quest"
                    || content_train_successors()
                        .any(|(owner, _, train)| owner == quest && active == Some(train)))
            {
                // These quests have since gained gameplay changes. Each citation
                // variant still resolves to the exact published predecessor.
                assert!(
                    npc_rules::legacy_defaults(catalogue, quest, &published).is_some(),
                    "{quest}"
                );
            } else {
                assert_eq!(active, Some(published), "{quest}");
            }
            for &citation in refreshed {
                assert_eq!(published_hash(quest, citation), published, "{quest}");
                let mut unrelated_revision = citation;
                unrelated_revision[0] ^= 1;
                assert_eq!(
                    published_hash(quest, unrelated_revision),
                    unrelated_revision
                );
            }
        }
        for (quest, current, previous) in
            gameplay_predecessors().chain(authored_gameplay_predecessors())
        {
            // `retain` judges Tibia Tales by its definition before the fountain clock.
            let active = active_before_fountain(catalogue, quest);
            // `retain` accepts the railway unit pin of the Beregar quest by its definition
            // before the Pythius journey.
            let beregar_railway = quest == "oteryn:quest.the_hidden_city_of_beregar_quest"
                && beregar_before_journey(catalogue) == current;
            if authored_gameplay_predecessors()
                .any(|(owner, pin, _)| owner == quest && pin == current)
            {
                assert_eq!(active, Some(published_unit(quest, current)), "{quest}");
            } else {
                assert!(
                    is_successor(quest, current, active) || beregar_railway,
                    "{quest}: {active:?}"
                );
            }
            let unit_pin = (beregar_railway || is_content_train_successor(quest, current, active))
                .then_some(current);
            for pin in previous.iter().copied().chain(unit_pin) {
                let actual = npc_rules::legacy_defaults(catalogue, quest, &pin);
                let defaults = if beregar_railway && pin == current {
                    // The q115 train 6 Pythius journey adds four tracks to the railway
                    // unit pin; the saved definition keeps every other track's initial
                    // (authored_bindings.rs).
                    catalogue
                        .declared_tracks()
                        .filter(|track| {
                            track.quest == quest
                                && !matches!(
                                    track.key.rsplit('/').next(),
                                    Some(
                                        "pythius_defeated"
                                            | "pythius_dungeon"
                                            | "pythius_fight"
                                            | "pythius_portal_open"
                                    )
                                )
                        })
                        .map(|track| (track.key.clone(), track.initial))
                        .collect()
                } else if pin == GRAVE_DANGER_PRE_ZELOS {
                    catalogue
                        .declared_tracks()
                        .filter(|track| track.quest == quest)
                        .map(|track| (track.key.clone(), track.initial))
                        .collect()
                } else if pin == TROLL_SABOTAGE_PRE_NPC {
                    [
                        (
                            "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/jump_timer"
                                .into(),
                            0,
                        ),
                        (
                            "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/questline"
                                .into(),
                            0,
                        ),
                    ]
                    .into()
                } else if pin == SCATTERBRAINED_BEFORE_JOURNEY {
                    // The journey extends the definition, so a saved blend keeps its initial.
                    catalogue
                        .declared_tracks()
                        .filter(|track| {
                            track.quest == quest && track.key.ends_with("/qready1-scatter-blend")
                        })
                        .map(|track| (track.key.clone(), track.initial))
                        .collect()
                } else if quest == ASURA_PALACE && pin == ASURA_THREE_CHAMBER_PIN {
                    // q115 train 5 registers the three-chamber save with the track
                    // initials of its snapshot (authored_bindings.rs).
                    asura_three_chamber_defaults()?
                } else {
                    Default::default()
                };
                if pin == super::super::reward_callbacks::OUTFIT_REWARDS_BEFORE_CITIZEN {
                    let historical = actual.ok_or("published Outfit defaults")?;
                    assert_eq!(historical.len(), 52);
                    assert_eq!(historical.get("oteryn:quest-progress/navigator"), Some(&-1));
                } else {
                    assert_eq!(actual, Some(&defaults), "{quest}");
                }
                let mut foreign = pin;
                foreign[0] ^= 1;
                assert!(npc_rules::legacy_defaults(catalogue, quest, &foreign).is_none());
            }
        }
        for (quest, active, saved, replacement) in npc_snapshot_predecessors() {
            assert_eq!(
                active_before_fountain(catalogue, quest),
                Some(active),
                "{quest}"
            );
            let defaults = npc_rules::legacy_defaults(catalogue, quest, &replacement)
                .ok_or("replacement NPC snapshot defaults")?;
            assert!(!defaults.is_empty(), "{quest}");
            assert_eq!(
                npc_rules::legacy_defaults(catalogue, quest, &saved),
                Some(defaults),
                "{quest}"
            );
            let mut foreign = saved;
            foreign[0] ^= 1;
            assert!(npc_rules::legacy_defaults(catalogue, quest, &foreign).is_none());
        }
        Ok(())
    }

    #[test]
    fn native_quest_journeys_can_continue_saves_from_main() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        for (quest, saved) in [
            (
                "oteryn:quest.too_hot_to_handle_quest",
                hash(b"c37288dbe48d92cf0b1ba0bb0a108d5690393d564beed3775be9b55583e0f2ae"),
            ),
            (
                "oteryn:quest.tower_defence_quest",
                hash(b"e83857acbdc70f0e3398417dd50fb1a0cae5d864dd580a6653dea645cd2f2a32"),
            ),
            ("oteryn:quest.troll_sabotage_quest", TROLL_SABOTAGE_PRE_NPC),
        ] {
            assert_ne!(loaded.catalogue().definition_hash(quest), Some(saved));
            assert!(
                npc_rules::legacy_defaults(loaded.catalogue(), quest, &saved).is_some(),
                "{quest}"
            );
        }
        Ok(())
    }

    #[test]
    fn accepts_every_changed_active_merge_base_pin() -> Result<(), String> {
        // Captured using load_embedded_quest_state at d4814672050acda4458f7d8129f351183df02b65.
        let saved = [
            (
                "oteryn:quest.authored.hive_born_world_change",
                hash(b"9db34a9d74b69bc46f47b39bfe3665cb009826d55cc02df1c5f9fee078fd12b6"),
            ),
            (
                "oteryn:quest.brotherhood_outfits_quest",
                hash(b"4269816e523e2daa58821cadf770d45b98da24e8d149800499f151904dee2905"),
            ),
            (
                "oteryn:quest.deeper_fibula_quest",
                hash(b"cf4bbe71022ae339892baec90149fb287837d1ae9736cc70f4b27fdd7cb22088"),
            ),
            (
                "oteryn:quest.demon_helmet_quest",
                hash(b"d8dc7ff3be9461581bca7600168cf4ee5de64d90e1ff622e52cabd7309a06028"),
            ),
            (
                "oteryn:quest.demon_oak",
                hash(b"057ad49a3c234eed32bb2eec994e78225d67424ba67796d099844eaa3d454a8e"),
            ),
            (
                "oteryn:quest.dream_warrior_outfits_quest",
                hash(b"549d02b6c708850ac156f8c1bda5211cae5ecf4b1cc4a12cf9e512278d4c191f"),
            ),
            (
                "oteryn:quest.dreamer_s_challenge_quest",
                hash(b"96bb73ad6a5a0e319707484af264d9d6ac48b3d7b5abdd767e7cdae115dc8d8c"),
            ),
            (
                "oteryn:quest.ferumbras_ascension_quest",
                hash(b"2c5453b476d04277fef5fcb9a0816805c039d3361eea70bf28ffda1846693c8f"),
            ),
            (
                "oteryn:quest.forgotten_knowledge_quest",
                hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
            ),
            (
                "oteryn:quest.grimvale_quest",
                hash(b"8485475de7287c1d16beffe6e14612fac04e2c8717c5c25ffb49012ea79d4de8"),
            ),
            (
                "oteryn:quest.hot_cuisine_quest",
                hash(b"d34cbfa3109adfc1d61e4ad871a88c097329b1510ed414d85dfbe8d590b5f4f2"),
            ),
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"f68593b143c5de45970b3a2375e9264d9781bc7968f59cc67c218b4e66cd05b3"),
            ),
            (
                "oteryn:quest.hydra_egg_quest",
                hash(b"78c0d4800b0094afbdf9a91ad444c7b8adbad1b2c6c5d8b3b48602837c69ffca"),
            ),
            (
                "oteryn:quest.nightmare_outfits_quest",
                hash(b"34b34208aeb0321bb2a60bb20de7521a3485153d0338c1e8b71269c22e836d9d"),
            ),
            (
                "oteryn:quest.outfit_and_addon_quests",
                hash(b"ce65daca1c0a3c499c3f23fe60ae01aeb517e1aaea4689022c055971de786e6f"),
            ),
            (
                "oteryn:quest.sam_s_old_backpack_quest",
                hash(b"e618fcebed1f65d871a0228c3f508c8fa74abae80f6c162585dda4dcff2e0364"),
            ),
            (
                "oteryn:quest.steal_from_thieves_quest",
                hash(b"ba0a6aa9a34a16c8e56ae191d6af5fbe3ce07928fafbeb50fffeeaf97b4f2672"),
            ),
            (
                "oteryn:quest.the_ape_city_quest",
                hash(b"18884601e04fc41671d5b24abc67f63cc0cf234813bc1f967ab24297871d1e05"),
            ),
            (
                "oteryn:quest.the_beginning_quest",
                hash(b"2b72c6adf88ff455b53f305bc0f8f35912a8de6fd520222a26bfc0e574e93852"),
            ),
            (
                "oteryn:quest.the_first_dragon_quest",
                hash(b"2000974093d7ce811040df0d025f3e725f0a624e5bb6f8c8fdccbda8c1e3dd66"),
            ),
        ];
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let mut missing = Vec::new();
        for (quest, pin) in saved {
            if catalogue.definition_hash(quest) != Some(pin)
                && npc_rules::legacy_defaults(catalogue, quest, &pin).is_none()
            {
                missing.push(quest);
            }
        }
        assert!(
            missing.is_empty(),
            "unrecognized merge-base saves: {missing:?}"
        );
        Ok(())
    }

    #[test]
    fn corrected_rewards_accept_published_character_progress() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        let hero = "oteryn:quest.hero_of_rathleton_quest";
        assert_eq!(
            catalogue.definition_hash(hero),
            Some(HERO_OF_RATHLETON_AFTER_QUEST_REPAIR)
        );
        assert_eq!(
            npc_rules::legacy_defaults(
                catalogue,
                hero,
                &HERO_OF_RATHLETON_BEFORE_REWARD_CORRECTION,
            ),
            Some(&Default::default())
        );
        let outfit = "oteryn:quest.outfit_and_addon_quests";
        assert_eq!(
            catalogue.definition_hash(outfit),
            Some(OUTFITS_AFTER_QUEST_REPAIR)
        );
        assert_eq!(
            npc_rules::legacy_defaults(catalogue, outfit, &OUTFITS_BEFORE_SHAMAN_ADDONS),
            Some(&Default::default())
        );
        Ok(())
    }

    #[test]
    fn troll_sabotage_accepts_staging_character_progress() -> Result<(), String> {
        let loaded = loader::load_embedded_quest_state("troll-sabotage-predecessor")
            .map_err(|error| format!("{error:?}"))?;
        let saved = hash(b"d21062c47e89ef2ed8ce2a3a73c505a8e0e0beb710aeb3ed8d99af3d04f79d51");
        let defaults = npc_rules::legacy_defaults(
            loaded.catalogue(),
            "oteryn:quest.troll_sabotage_quest",
            &saved,
        )
        .ok_or("Troll Sabotage staging predecessor")?;
        assert!(defaults.is_empty());
        Ok(())
    }

    #[test]
    fn train_four_accepts_staging_successor_saves() -> Result<(), String> {
        let state = loader::load_embedded_quest_state("train-four-staging-successor")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        // Unfinished saves written on staging carry the earlier train successor of the
        // same unit pin; the writer accepts only the active hash or a listed predecessor.
        for (quest, staging) in [
            (
                "oteryn:quest.the_rookie_guard_quest",
                hash(b"c4b9cdca70ca0d3a9567c1eb5b95f151f877f15e1151d16aabb105fc0c6489c3"),
            ),
            (
                "oteryn:quest.the_inquisition_quest",
                hash(b"4a94af602928fe9581150b4d1ace34719a0f5ba5f2ec7518d98c4dcdaad7513a"),
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(staging), "{quest}");
            assert_eq!(
                npc_rules::legacy_defaults(catalogue, quest, &staging),
                Some(&Default::default()),
                "{quest}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "published_quest_pins_train_tests.rs"]
mod train_tests;
