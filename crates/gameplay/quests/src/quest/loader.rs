//! The QuestState content loader (QUEST-LOWER-1; QUEST-STATE-0 §13.2).
//!
//! `content/quests/missions/quest-state.json` is generated from the Quest definitions by
//! `tools/content-schema/quest-authoring/quest_state_lowering.py`: per quest, its tracks and
//! transitions under Oteryn keys, each with its source key kept as a source binding. It is
//! embedded at build time and [`load_embedded_quest_state`] parses it into a
//! [`QuestStateCatalogue`] for the server's content revision. Any unknown field, effect kind or
//! comparison, a record naming another quest, or a catalogue `QuestStateCatalogue::new`
//! refuses fails the whole load closed; nothing is skipped.
//!
//! An effect whose source `from` was not lowered exactly (`from_exact: false`: the generator
//! kept one comparison of a compound source condition) is not executable: it loads as
//! [`QuestEffectKind::Computed`], so its transition is refused `NOT_SUPPORTED` until the omitted
//! predicates are lowered, and never runs on a partial guard.
//!
//! The source keys and the NPC `requested_by` bindings stay beside the catalogue
//! ([`LoweredQuestState`]): they are content evidence for the callers that bind them
//! (NPC-QUEST-CONTENT-1) and never reach the store or the wire.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::IgnoredAny;

use super::{
    QuestCatalogueError, QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue,
    QuestTrack, QuestTransition,
};

crate::quest::native_facts::objects::facts!("loader.json",
    sewer_track: &'static str => text,
    sewer_source: &'static str => text,
    rotten_access: &'static str => text,
    rotten_door: &'static str => text,
    payback_quest: &'static str => text,
    payback_death: &'static str => text,
    payback_report: &'static str => text,
    payback_entrance: &'static str => text,
    outfit_quest: &'static str => text,
    late_outfit_transitions: [&'static str; 1] => texts,
    late_outfit_tracks: [&'static str; 1] => texts,
);

const EMBEDDED: &str = include_str!("../../../../../content/quests/missions/quest-state.json");
const SCHEMA: &str = "OTERYN_QUEST_STATE_LOWERING/v1";

/// The NPC dialogue a source transition was written from (format §3.2): the source NPC bundle
/// key, the player keywords and the dialogue topics around the write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestRequestedBy {
    pub npc: String,
    pub keywords: Vec<QuestKeyword>,
    pub topics: Vec<i64>,
}

/// A player keyword: the word, or a text reference where the source phrase is not committed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum QuestKeyword {
    Word(String),
    TextRef(QuestTextRef),
}

/// The SHA-256 and byte length of a source phrase (LICENSE-ASSETS.md: no source text).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestTextRef {
    pub sha256: String,
    pub length: u64,
    pub placeholders: Vec<String>,
}

/// The loaded catalogue with its content-side bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweredQuestState {
    catalogue: QuestStateCatalogue,
    source_tracks: BTreeMap<String, String>,
    requested_by: BTreeMap<String, QuestRequestedBy>,
    counts: QuestStateCounts,
}

/// What a load lowered: the quests and transitions, and the transitions refused
/// `NOT_SUPPORTED` (a `Computed` effect), with their explicit `COMPUTED` and inexact
/// (`from_exact: false`) effects counted apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QuestStateCounts {
    pub quests: usize,
    pub transitions: usize,
    pub not_supported: usize,
    pub explicit_computed: usize,
    pub inexact: usize,
}

impl LoweredQuestState {
    #[must_use]
    pub fn catalogue(&self) -> &QuestStateCatalogue {
        &self.catalogue
    }

    /// The source key a track was lowered from.
    #[must_use]
    pub fn source_track(&self, track: &str) -> Option<&str> {
        self.source_tracks.get(track).map(String::as_str)
    }

    /// The NPC dialogue that requests a transition, when its source write was an NPC's.
    #[must_use]
    pub fn requested_by(&self, transition: &str) -> Option<&QuestRequestedBy> {
        self.requested_by.get(transition)
    }

    #[must_use]
    pub fn counts(&self) -> QuestStateCounts {
        self.counts
    }
}

/// Why the lowered quest content does not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestLoadError {
    Json(String),
    Schema(String),
    ForeignRecord(String),
    Comparison(String),
    Effect(String),
    Catalogue(QuestCatalogueError),
}

// Every field is named, the unread ones as `IgnoredAny`, so an unknown field fails the load.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: String,
    #[serde(rename = "classification")]
    _classification: IgnoredAny,
    #[serde(rename = "family")]
    _family: IgnoredAny,
    #[serde(rename = "contract")]
    _contract: IgnoredAny,
    #[serde(rename = "authoring_sources")]
    _authoring_sources: IgnoredAny,
    #[serde(rename = "counts")]
    _counts: IgnoredAny,
    quests: Vec<Quest>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Quest {
    quest: String,
    #[serde(rename = "source_quest")]
    _source_quest: IgnoredAny,
    #[serde(rename = "completion")]
    _completion: IgnoredAny,
    tracks: Vec<Track>,
    transitions: Vec<Transition>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    key: String,
    quest: String,
    initial: i64,
    min: i64,
    max: i64,
    #[serde(rename = "bounds_basis")]
    _bounds_basis: IgnoredAny,
    source_key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Transition {
    #[serde(default)]
    world_change: Option<String>,
    key: String,
    quest: String,
    completes: bool,
    effects: Vec<Effect>,
    requested_by: Option<RequestedBy>,
    #[serde(rename = "source")]
    _source: IgnoredAny,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effect {
    track: String,
    from: Tagged,
    from_exact: bool,
    effect: Tagged,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tagged {
    #[serde(alias = "kind")]
    op: String,
    value: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestedBy {
    npc: String,
    keywords: Vec<QuestKeyword>,
    topics: Vec<i64>,
}

/// Load the embedded lowered quest content for `content_revision`.
pub fn load_embedded_quest_state(
    content_revision: &str,
) -> Result<LoweredQuestState, QuestLoadError> {
    check_entry_documents()?;
    super::embedded_catalogues::check().map_err(QuestLoadError::Json)?;
    let lowered = lower_embedded_quest_state(content_revision)?;
    let bindings = super::authored_bindings::embedded::load().map_err(QuestLoadError::Json)?;
    let mut lowered = admit_native_bindings(lowered, bindings.as_ref())?;
    if let Some(rows) = &lowered.catalogue.authored_bindings {
        use super::authored_bindings::embedded::shared_events;
        shared_events::refuse_shared_events(
            &rows.source,
            &rows.world,
            &rows.rewards,
            shared_events::ACCEPTED_PAIRS,
            &shared_events::shipped_documents(),
        )
        .map_err(QuestLoadError::Json)?;
    }
    super::published_quest_pins::retain_authored_predecessors(&mut lowered.catalogue);
    super::reward_callbacks::retain_cyclops_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_qc_reward_predecessors(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::top_of_the_city::retain_predecessor(&mut lowered.catalogue);
    super::published_quest_pins::retain_source_route_predecessors(&mut lowered.catalogue);
    super::authored_bindings::retain_horse_station_predecessor(&mut lowered.catalogue);
    super::published_quest_pins::retain_quest_slice_predecessors(&mut lowered.catalogue);
    super::authored_bindings::personal_events::verify(&lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::world_contributions::verify(&lowered.catalogue).map_err(QuestLoadError::Json)?;
    super::definition_predecessors::verify(&lowered.catalogue).map_err(QuestLoadError::Json)?;
    Ok(lowered)
}

/// Admit a complete explicit binding snapshot instead of the compiled binding registry.
/// Both routes use the same canonical recipe evidence and existing native quest owners.
pub fn load_embedded_quest_state_with_bindings(
    content_revision: &str,
    bindings: &super::authored_bindings::Bindings,
) -> Result<LoweredQuestState, QuestLoadError> {
    check_entry_documents()?;
    admit_native_bindings(
        lower_embedded_quest_state(content_revision)?,
        Some(bindings),
    )
}

/// Lowering and the bindings read these rows through lookups that cannot report an invalid
/// document, so it is refused by its file name before either starts.
fn check_entry_documents() -> Result<(), QuestLoadError> {
    super::authored_bindings::personal_events::check().map_err(QuestLoadError::Json)?;
    super::world_contributions::check().map_err(QuestLoadError::Json)?;
    super::definition_pins::check().map_err(QuestLoadError::Json)?;
    super::mechanic_tables::check().map_err(QuestLoadError::Json)?;
    super::native_kills::check().map_err(QuestLoadError::Json)?;
    super::grizzly_adams::regional_tasks::check().map_err(QuestLoadError::Json)?;
    super::kill_objectives::check().map_err(QuestLoadError::Json)?;
    super::world_change_journals::check().map_err(QuestLoadError::Json)?;
    super::admission_binding::check_shared_routes().map_err(QuestLoadError::Json)?;
    super::npc_rules::programmes::check().map_err(QuestLoadError::Json)?;
    super::shared_world_progress::check().map_err(QuestLoadError::Json)?;
    super::classic_talk::check().map_err(QuestLoadError::Json)?;
    super::published_quest_pins::check().map_err(QuestLoadError::Json)
}

fn admit_native_bindings(
    mut lowered: LoweredQuestState,
    bindings: Option<&super::authored_bindings::Bindings>,
) -> Result<LoweredQuestState, QuestLoadError> {
    lowered.catalogue.native_recipe_evidence = Some(std::sync::Arc::new(
        super::authored_bindings::embedded::RecipeEvidence::embedded()
            .map_err(QuestLoadError::Json)?,
    ));
    if let Some(bindings) = bindings {
        bindings.validate().map_err(QuestLoadError::Json)?;
        if !bindings.quests.is_empty() {
            let predecessors =
                super::completion_sets::journey_predecessors(&lowered.catalogue, bindings)
                    .map_err(QuestLoadError::Json)?;
            lowered.catalogue = bindings
                .attach(&lowered.catalogue)
                .map_err(QuestLoadError::Json)?;
            for (quest, predecessor) in predecessors {
                lowered
                    .catalogue
                    .predecessors
                    .entry(quest)
                    .or_default()
                    .push(predecessor);
            }
            for quest in &bindings.quests {
                let source = quest.sources.join(";");
                for track in &quest.tracks {
                    // A shared native counter keeps its donor witness (shared_tracks.rs).
                    lowered
                        .source_tracks
                        .entry(track.key.clone())
                        .or_insert_with(|| source.clone());
                }
            }
        }
    }
    lowered.catalogue =
        super::native_kills::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::completion_sets::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::arena_completion::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    super::world_callbacks::retain_tinder_box_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::autumn_vintage::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    super::published_quest_pins::retain_hunt_and_wrath_predecessors(&mut lowered.catalogue);
    super::reward_callbacks::retain_shadows_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    retain_quest_binding_predecessors(&mut lowered.catalogue).map_err(QuestLoadError::Json)?;
    // An empty binding snapshot keeps the predecessor set from the legacy loader.
    super::npc_rules::retain_kilmaresh_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_dream_warden_predecessors(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::published_quest_pins::retain_predecessors(&mut lowered.catalogue);
    super::published_quest_pins::retain_daily_predecessors(&mut lowered.catalogue);
    super::targuna_arrival::retain_predecessor(&mut lowered.catalogue);
    Ok(lowered)
}

// Reconstruct the staging definitions for saves that were already in progress
// before these bindings. Only the changed tracks and writer keys differ.
pub(crate) fn retain_quest_binding_predecessors(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    use super::{NpcDefinitionPredecessor, definition_hash, reward_callbacks};

    let rewards = reward_callbacks::load()?;
    for (quest, before) in super::definition_predecessors::before_quest_bindings()? {
        if catalogue.definition_hash(quest).is_none() {
            continue;
        }
        let mut tracks: std::collections::BTreeMap<_, _> = catalogue
            .tracks
            .iter()
            .filter(|(key, track)| {
                track.quest == quest && Some(key.as_str()) != before.track.as_deref()
            })
            .map(|(key, track)| (key.clone(), track.clone()))
            .collect();
        let mut transitions: std::collections::BTreeMap<_, _> = catalogue
            .transitions
            .iter()
            .filter(|(key, transition)| {
                transition.quest == quest && Some(key.as_str()) != before.world_callback.as_deref()
            })
            .map(|(key, transition)| (key.clone(), transition.clone()))
            .collect();
        for key in &before.rewards {
            let callback = rewards
                .iter()
                .find(|row| row.key == *key)
                .ok_or("quest reward")?;
            transitions.remove(key);
            transitions.remove(&reward_callbacks::reward_rule_key(callback)?);
        }
        if quest == reward_callbacks::MAKESHIFT_QUEST {
            tracks
                .get_mut(reward_callbacks::MAKESHIFT_QUALIFICATION)
                .ok_or("Makeshift qualification")?
                .max = 2;
            transitions.remove(reward_callbacks::MAKESHIFT_BASE_USE);
            transitions.remove(reward_callbacks::MAKESHIFT_FINAL_USE);
        }
        let hash = definition_hash(quest, &tracks, &transitions);
        catalogue
            .predecessors
            .entry(quest.into())
            .or_default()
            .push(NpcDefinitionPredecessor {
                hash: super::published_quest_pins::published_hash(quest, hash),
                defaults: Default::default(),
            });
    }
    Ok(())
}

pub(super) fn lower_embedded_quest_state(
    content_revision: &str,
) -> Result<LoweredQuestState, QuestLoadError> {
    let mut lowered = parse_quest_state(EMBEDDED, content_revision)?;
    // Native goals own their zero-based counters before callbacks add read-only guards.
    lowered.catalogue =
        super::native_kill_goals::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::kill_objectives::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::lions_rock::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::world_change_journals::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::carried_demand::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::last_creep_native::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::elvenbane::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::classic_dialogue::extend_rottin(lowered.catalogue).map_err(QuestLoadError::Json)?;
    // Zelos's passage advances the donor questline to Jack's report stage.
    lowered.catalogue =
        super::grave_danger::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue = super::world_callbacks::extend(
        super::reward_callbacks::declare_tracks(lowered.catalogue).map_err(QuestLoadError::Json)?,
    )
    .map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::fire_feathered_native::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::shared_world_progress::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::monk_shrines::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::threatened_dreams::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::classic_dialogue::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::liquid_black::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::wrath_sleeping_dragon::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::grizzly_adams::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::rotten_blood::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::rotten_blood::area_icons::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::soul_war::source_items::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::dark_trails::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::isle_of_evil::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::source_deaths::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue = super::timers::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.source_tracks.insert(
        super::rotten_blood::ACCESS_TRACK.into(),
        FACTS.rotten_access.into(),
    );
    lowered.source_tracks.insert(
        super::rotten_blood::ACCESS_DOOR_TRACK.into(),
        FACTS.rotten_door.into(),
    );
    // These explicitly authored native adaptations carry their own source witnesses;
    // their progress tracks are absent from the donor-lowered mission catalogue.
    for callback in super::fire_feathered_native::callbacks()
        .into_iter()
        .chain(super::shared_world_progress::callbacks())
        .chain(super::last_creep_native::callbacks().map_err(QuestLoadError::Json)?)
        .chain(super::world_callbacks::load().map_err(QuestLoadError::Json)?)
        .filter(|callback| {
            !callback
                .sources
                .iter()
                .any(|source| source.starts_with("oteryn-authored:"))
        })
    {
        for storage in callback.storage {
            lowered
                .source_tracks
                .entry(storage.track)
                .or_insert_with(|| callback.sources.join(";"));
        }
    }
    // The Outfit NPC and reward predecessors were published before q115 Griffinclaw.
    let late_outfit = take_late_outfit_transitions(&mut lowered.catalogue)?;
    let before_npc_rewards = lowered.catalogue.clone();
    lowered.catalogue = super::npc_rules::extend(lowered.catalogue, &lowered.source_tracks)
        .map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_outfit_reward_predecessor(
        before_npc_rewards,
        &mut lowered.catalogue,
    )
    .map_err(QuestLoadError::Json)?;
    restore_late_outfit_transitions(&mut lowered.catalogue, late_outfit);
    // Complete NPC reward activations and counters before validating native goals.
    lowered.catalogue =
        super::reward_callbacks::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    lowered.catalogue =
        super::death_objectives::extend(lowered.catalogue).map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_golden_reward_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_oramond_civic_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_unnatural_selection_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::last_creep_native::retain_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_warrior_reward_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::reward_callbacks::retain_arito_reward_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::native_kill_goals::validate_closed(&lowered.catalogue).map_err(QuestLoadError::Json)?;
    // Crystal 201189f, data-global/scripts/lib/register_actions.lua:921-926.
    // This tool-owned auxiliary flag is outside the captured NPC track inventory.
    lowered
        .source_tracks
        .insert(FACTS.sewer_track.into(), FACTS.sewer_source.into());
    super::native_kill_goals::validate_closed(&lowered.catalogue).map_err(QuestLoadError::Json)?;
    // Authored world programmes lower their tracks from the pinned canonical recipe.
    // Register that evidence after legacy NPC alias compilation, retaining every
    // existing donor storage binding and never presenting a new track as Lua storage.
    for callback in super::world_callbacks::load().map_err(QuestLoadError::Json)? {
        if let Some(source) = callback
            .sources
            .iter()
            .find(|source| source.starts_with("canonical:"))
        {
            for storage in &callback.storage {
                if lowered
                    .catalogue
                    .track(&storage.track)
                    .is_some_and(|track| track.quest == callback.quest)
                {
                    lowered
                        .source_tracks
                        .entry(storage.track.clone())
                        .or_insert_with(|| source.clone());
                }
            }
        }
    }
    // The additive death callback owns this predecessor independently of
    // whether native bindings are imported by the caller.
    super::source_deaths::retain_overlord_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::source_deaths::retain_secret_library_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::fire_feathered_native::retain_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::liquid_black::retain_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::rottin_walls::retain_predecessor(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::world_callbacks::retain_pits_predecessor(&mut lowered.catalogue);
    retain_wrath_payback_predecessor(&mut lowered.catalogue).map_err(QuestLoadError::Json)?;
    super::bewitched::retain_predecessor(&mut lowered.catalogue).map_err(QuestLoadError::Json)?;
    let mut lowered = restrict_runtime_scope(lowered, content_revision)?;
    super::source_deaths::retain_computed_predecessors(&mut lowered.catalogue)
        .map_err(QuestLoadError::Json)?;
    super::published_quest_pins::retain_predecessors(&mut lowered.catalogue);
    Ok(lowered)
}

/// Payback adds three transitions over existing tracks and leaves their bounds intact.
fn retain_wrath_payback_predecessor(catalogue: &mut QuestStateCatalogue) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let quest = FACTS.payback_quest;
    let death = super::death_objectives::load()?
        .iter()
        .find(|row| row.key == FACTS.payback_death)
        .ok_or("Payback terminal objective")?;
    let npc = super::reward_callbacks::load()?
        .into_iter()
        .find(|row| row.key == FACTS.payback_report)
        .ok_or("Payback report")?;
    let digest: String = Sha256::digest(serde_json::to_vec(death).map_err(|e| e.to_string())?)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let death_plan = format!("oteryn:quest-death-plan/{digest}");
    let npc_plan = super::reward_callbacks::reward_rule_key(&npc)?;
    let mut previous: BTreeMap<_, _> = catalogue
        .transitions
        .iter()
        .filter(|(_, transition)| transition.quest == quest)
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    for key in [
        FACTS.payback_entrance.to_owned(),
        death.key.clone(),
        death_plan,
        npc.key,
        npc_plan,
    ] {
        if previous.remove(&key).is_none() {
            return Err(format!("missing Payback transition {key}"));
        }
    }
    let hash = super::definition_hash(quest, &catalogue.tracks, &previous);
    catalogue
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

const OUTFIT_QUEST: &str = FACTS.outfit_quest;
/// World callbacks added to the Outfit quest after its NPC and reward predecessors
/// were published (q115 Druid Griffinclaw, 16fbd31e55).
const LATE_OUTFIT_TRANSITIONS: [&str; 1] = FACTS.late_outfit_transitions;
/// Tracks that only those late callbacks use.
const LATE_OUTFIT_TRACKS: [&str; 1] = FACTS.late_outfit_tracks;

fn take_late_outfit_transitions(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(Vec<QuestTransition>, Vec<QuestTrack>), QuestLoadError> {
    let mut late = Vec::new();
    for key in LATE_OUTFIT_TRANSITIONS {
        if catalogue
            .transitions
            .get(key)
            .is_none_or(|transition| transition.quest != OUTFIT_QUEST)
        {
            return Err(QuestLoadError::Json(format!(
                "late Outfit transition {key}"
            )));
        }
        late.extend(catalogue.transitions.remove(key));
    }
    let mut tracks = Vec::new();
    for key in LATE_OUTFIT_TRACKS {
        if catalogue
            .tracks
            .get(key)
            .is_none_or(|track| track.quest != OUTFIT_QUEST)
        {
            return Err(QuestLoadError::Json(format!("late Outfit track {key}")));
        }
        tracks.extend(catalogue.tracks.remove(key));
    }
    rehash_outfit(catalogue);
    Ok((late, tracks))
}

fn restore_late_outfit_transitions(
    catalogue: &mut QuestStateCatalogue,
    (late, tracks): (Vec<QuestTransition>, Vec<QuestTrack>),
) {
    for track in tracks {
        catalogue.tracks.insert(track.key.clone(), track);
    }
    for transition in late {
        catalogue
            .transitions
            .insert(transition.key.clone(), transition);
    }
    rehash_outfit(catalogue);
}

fn rehash_outfit(catalogue: &mut QuestStateCatalogue) {
    let hash = super::definition_hash(OUTFIT_QUEST, &catalogue.tracks, &catalogue.transitions);
    catalogue.hashes.insert(OUTFIT_QUEST.into(), hash);
}

fn restrict_runtime_scope(
    mut lowered: LoweredQuestState,
    content_revision: &str,
) -> Result<LoweredQuestState, QuestLoadError> {
    // Preserve source captures and their counts; only the production catalogue
    // and its executable bindings are filtered by the owner's target scope.
    let npc_legacy = std::mem::take(&mut lowered.catalogue.npc_legacy);
    let mut predecessors = std::mem::take(&mut lowered.catalogue.predecessors);
    predecessors.retain(|quest, _| super::in_runtime_scope(quest));
    lowered.catalogue = QuestStateCatalogue::new(
        content_revision,
        lowered
            .catalogue
            .tracks
            .values()
            .filter(|track| super::in_runtime_scope(&track.quest))
            .cloned()
            .collect(),
        lowered
            .catalogue
            .transitions
            .values()
            .filter(|transition| super::in_runtime_scope(&transition.quest))
            .cloned()
            .collect(),
    )
    .map_err(QuestLoadError::Catalogue)?;
    lowered.catalogue.npc_legacy = npc_legacy;
    lowered.catalogue.predecessors = predecessors;
    lowered
        .source_tracks
        .retain(|key, _| lowered.catalogue.track(key).is_some());
    lowered
        .requested_by
        .retain(|key, _| lowered.catalogue.transition(key).is_some());
    Ok(lowered)
}

/// Parse one lowered quest content document for `content_revision`.
pub fn parse_quest_state(
    text: &str,
    content_revision: &str,
) -> Result<LoweredQuestState, QuestLoadError> {
    let document: Document =
        serde_json::from_str(text).map_err(|error| QuestLoadError::Json(error.to_string()))?;
    if document.schema != SCHEMA {
        return Err(QuestLoadError::Schema(document.schema));
    }
    let mut tracks = Vec::new();
    let mut transitions = Vec::new();
    let mut source_tracks = BTreeMap::new();
    let mut requested_by = BTreeMap::new();
    let mut counts = QuestStateCounts {
        quests: document.quests.len(),
        ..QuestStateCounts::default()
    };
    for quest in document.quests {
        for track in quest.tracks {
            if track.quest != quest.quest {
                return Err(QuestLoadError::ForeignRecord(track.key));
            }
            source_tracks.insert(track.key.clone(), track.source_key);
            tracks.push(QuestTrack {
                key: track.key,
                quest: track.quest,
                initial: track.initial,
                min: track.min,
                max: track.max,
            });
        }
        for transition in quest.transitions {
            if transition.quest != quest.quest {
                return Err(QuestLoadError::ForeignRecord(transition.key));
            }
            let effects = transition
                .effects
                .into_iter()
                .map(|effect| {
                    counts.explicit_computed += usize::from(effect.effect.op == "COMPUTED");
                    counts.inexact += usize::from(!effect.from_exact);
                    let from = comparison(&effect.from)
                        .ok_or_else(|| QuestLoadError::Comparison(transition.key.clone()))?;
                    let kind = effect_kind(&effect.effect)
                        .ok_or_else(|| QuestLoadError::Effect(transition.key.clone()))?;
                    Ok(QuestEffect {
                        from,
                        effect: if effect.from_exact {
                            kind
                        } else {
                            QuestEffectKind::Computed
                        },
                        track: effect.track,
                    })
                })
                .collect::<Result<Vec<_>, QuestLoadError>>()?;
            if let Some(binding) = transition.requested_by {
                requested_by.insert(
                    transition.key.clone(),
                    QuestRequestedBy {
                        npc: binding.npc,
                        keywords: binding.keywords,
                        topics: binding.topics,
                    },
                );
            }
            counts.transitions += 1;
            counts.not_supported += usize::from(
                effects
                    .iter()
                    .any(|effect| effect.effect == QuestEffectKind::Computed),
            );
            transitions.push(QuestTransition {
                world_change: transition.world_change,
                key: transition.key,
                quest: transition.quest,
                effects,
                completes: transition.completes,
                experience: None,
            });
        }
    }
    let catalogue = QuestStateCatalogue::new(content_revision, tracks, transitions)
        .map_err(QuestLoadError::Catalogue)?;
    Ok(LoweredQuestState {
        catalogue,
        source_tracks,
        requested_by,
        counts,
    })
}

fn comparison(from: &Tagged) -> Option<QuestComparison> {
    Some(match (from.op.as_str(), from.value) {
        ("ANY", None) => QuestComparison::Any,
        ("EQ", Some(value)) => QuestComparison::Eq(value),
        ("NE", Some(value)) => QuestComparison::Ne(value),
        ("LT", Some(value)) => QuestComparison::Lt(value),
        ("LE", Some(value)) => QuestComparison::Le(value),
        ("GT", Some(value)) => QuestComparison::Gt(value),
        ("GE", Some(value)) => QuestComparison::Ge(value),
        _ => return None,
    })
}

fn effect_kind(effect: &Tagged) -> Option<QuestEffectKind> {
    Some(match (effect.op.as_str(), effect.value) {
        ("SET", Some(value)) => QuestEffectKind::Set(value),
        ("ADD", Some(value)) => QuestEffectKind::Add(value),
        ("SET_NOW", None) => QuestEffectKind::SetNow,
        ("COMPUTED", None) => QuestEffectKind::Computed,
        _ => return None,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;
