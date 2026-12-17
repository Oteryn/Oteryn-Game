//! Explicit native stage bindings for authored recipes. Names and recipe prose never select a target.
//!
//! A binding set belongs to the same immutable catalogue as its tracks and transitions.
//! The ordinary NPC/world/kill owners remain the only execution and durable-write paths.
pub mod actor_admission;
pub mod collection;
pub mod door_use;
pub(crate) mod embedded;
pub mod hits;
mod imported_recipe;
mod occurrence;
pub(super) use occurrence::retain_horse_station_predecessor;
pub use occurrence::{
    HORSE_RENTAL_CALLBACKS, HORSE_RENTAL_MOUNTS, HORSE_RENTAL_TRACK, HORSE_STATION_QUEST,
    Occurrence, PersonalEventProfile, bored_witch_exchange, counter_canonical_quest,
    counter_helper_quest, personal_event_offered, personal_event_profile, wyda_blood_herb_opening,
};
mod npc_keys;
pub use npc_keys::native_dialogue_npcs;
pub mod kills;
mod progress_storage;
mod shared_tracks;
mod state_operations;
pub mod task_board_use;
pub mod terrain_use;
pub use kills::KillCounter;

use super::reward_callbacks::RewardCallback;
use super::world_callbacks::Callback;
use super::{QuestStateCatalogue, QuestTrack, QuestTransition};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const MAX_BINDING_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_BOUND_QUESTS: usize = 512;
pub const MAX_BOUND_STAGES: usize = 8_192;
// The base loader caps its registry separately, and each authored world callback uses one stage.
const MAX_COMPOSED_WORLD_CALLBACKS: usize =
    super::world_callbacks::MAX_EMBEDDED_CALLBACKS + MAX_BOUND_STAGES;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub key: String,
    pub initial: i64,
    pub minimum: i64,
    pub maximum: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Trigger {
    NpcDialogue {
        callback: Box<RewardCallback>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        alternatives: Vec<RewardCallback>,
    },
    CarriedUse {
        callback: Box<RewardCallback>,
    },
    MapUse {
        callback: Box<Callback>,
    },
    StepIn {
        callback: Box<Callback>,
    },
    Kill {
        counter: Box<KillCounter>,
    },
    Hit {
        objective: Box<hits::HitObjective>,
    },
    Collect {
        collection: Box<collection::Collection>,
    },
    TerrainUse {
        usage: Box<terrain_use::TerrainUse>,
    },
    TaskBoardUse {
        usage: Box<task_board_use::TaskBoardUse>,
    },
    DoorUse {
        usage: Box<door_use::DoorUse>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub key: String,
    pub completes: bool,
    pub trigger: Trigger,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BoundQuest {
    pub quest: String,
    pub recipe_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<Occurrence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission: Option<actor_admission::ActorAdmission>,
    pub tracks: Vec<Track>,
    pub stages: Vec<Stage>,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct Bindings {
    pub schema: u16,
    pub quests: Vec<BoundQuest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RuntimeBindings {
    pub(super) source: Bindings,
    pub(super) world: Vec<Callback>,
    pub(super) gated_world_operations: Vec<QuestTransition>,
    pub(super) rewards: Vec<RewardCallback>,
}

impl Bindings {
    /// Parse a closed, finite native binding document. This alone grants no gameplay authority.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BINDING_BYTES {
            return Err("authored binding byte bound".into());
        }
        let bindings: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        bindings.validate()?;
        Ok(bindings)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema != 1
            || self
                .quests
                .iter()
                .flat_map(|q| &q.stages)
                .filter(|s| matches!(s.trigger, Trigger::Kill { .. }))
                .count()
                > kills::MAX_KILL_BINDINGS
            || self.quests.len() > MAX_BOUND_QUESTS
            || self
                .quests
                .iter()
                .flat_map(|q| &q.stages)
                .map(|s| match &s.trigger {
                    Trigger::NpcDialogue { alternatives, .. } => 1 + alternatives.len(),
                    _ => 1,
                })
                .sum::<usize>()
                + self
                    .quests
                    .iter()
                    .filter(|quest| quest.occurrence.is_some())
                    .count()
                > MAX_BOUND_STAGES
        {
            return Err("authored binding bounds/schema".into());
        }
        let mut quests = BTreeSet::new();
        let mut transitions = BTreeSet::new();
        for quest in &self.quests {
            if !super::valid_quest_key(&quest.quest)
                || !quest.quest.starts_with("oteryn:quest.")
                || !quests.insert(&quest.quest)
                || (quest.tracks.is_empty()
                    && !quest
                        .stages
                        .iter()
                        .all(super::world_contributions::is_stateless_contribution))
                || quest.tracks.len() > 128
                || quest.stages.is_empty()
                || quest.stages.len() > 128
                || !digest(&quest.recipe_sha256)
                || quest.sources.is_empty()
                || quest.sources.len() > 16
                || quest
                    .sources
                    .iter()
                    .any(|s| s.is_empty() || s.len() > 1024 || !s.is_ascii())
            {
                return Err("authored quest identity/source/bounds".into());
            }
            if let Some(occurrence) = &quest.occurrence {
                occurrence.validate(quest)?;
                if !transitions.insert(&occurrence.restart().key) {
                    return Err("authored save restart binding collision".into());
                }
            }
            if let Some(admission) = &quest.admission {
                admission.validate(&quest.quest)?;
                if let Some(key) = &admission.premium_at
                    && !(admission.premium && quest.stages.iter().any(|stage| {
                        matches!(&stage.trigger, Trigger::NpcDialogue { callback, alternatives }
                            if alternatives.is_empty() && callback.key == *key
                                && callback.requires_premium && callback.blessing_purchase.is_some())
                    }))
                {
                    return Err("scoped Premium admission requires its exact NPC blessing purchase".into());
                }
            }
            let mut tracks = BTreeSet::new();
            for track in &quest.tracks {
                if !super::valid_quest_key(&track.key)
                    || !tracks.insert(&track.key)
                    || !(track.minimum <= track.initial && track.initial <= track.maximum)
                {
                    return Err("authored track identity/bounds".into());
                }
            }
            let mut stages = BTreeSet::new();
            for stage in &quest.stages {
                if stage.key.is_empty()
                    || stage.key.len() > 128
                    || !stage.key.is_ascii()
                    || !stages.insert(&stage.key)
                {
                    return Err("authored stage identity".into());
                }
                if let Trigger::NpcDialogue { alternatives, .. } = &stage.trigger {
                    if alternatives.len() >= 32 {
                        return Err("TALK callback group bound".into());
                    }
                    for callback in stage.trigger.reward_callbacks() {
                        super::reward_callbacks::validate_callbacks(std::slice::from_ref(
                            callback,
                        ))?;
                        if callback.quest != quest.quest
                            || !transitions.insert(&callback.key)
                            || callback.carried_item.is_some()
                            || !callback.participants.is_empty()
                            || callback
                                .state_ops
                                .iter()
                                .any(|op| !state_operations::valid(quest, op))
                            || callback.weighted_exchange.as_ref().is_some_and(|exchange| {
                                exchange.world_change.is_some()
                                    && (stage.completes
                                        || quest.occurrence.as_ref().is_some_and(|occurrence| {
                                            Some(occurrence.gate())
                                                != exchange.world_change.as_deref()
                                        }))
                            })
                            || (callback.storage.is_empty()
                                && super::world_contributions::ship_coal(callback).is_none())
                            || callback.storage.iter().any(|s| {
                                s.increment
                                    || s.at_least
                                    || quest.tracks.iter().find(|t| t.key == s.track).is_none_or(
                                        |t| {
                                            s.minimum < t.minimum
                                                || s.maximum > t.maximum
                                                || !(t.minimum..=t.maximum).contains(&s.set)
                                        },
                                    )
                            })
                        {
                            return Err("native TALK foreign or unsupported stage".into());
                        }
                    }
                    continue;
                }
                if let Trigger::Hit { objective } = &stage.trigger {
                    objective.validate(quest)?;
                    if !transitions.insert(&objective.key) {
                        return Err("authored hit binding collision".into());
                    }
                    continue;
                }
                if let Trigger::TaskBoardUse { usage } = &stage.trigger {
                    usage.validate(quest)?;
                    if stage.completes || !transitions.insert(&usage.key) {
                        return Err("authored Task Board entry collision/completion".into());
                    }
                    continue;
                }
                if let Trigger::DoorUse { usage } = &stage.trigger {
                    usage.validate(quest)?;
                    if !transitions.insert(&usage.key) {
                        return Err("authored door USE binding collision".into());
                    }
                    continue;
                }
                if let Trigger::TerrainUse { usage } = &stage.trigger {
                    usage.validate(quest)?;
                    if !transitions.insert(&usage.key) {
                        return Err("authored terrain USE binding collision".into());
                    }
                    continue;
                }
                if let Trigger::Collect { collection } = &stage.trigger {
                    collection.validate(quest)?;
                    if !transitions.insert(&collection.key) {
                        return Err("authored collection binding collision".into());
                    }
                    continue;
                }
                if let Trigger::Kill { counter } = &stage.trigger {
                    counter.validate(quest)?;
                    if counter.encounter_source.is_some() && stage.completes {
                        return Err(
                            "encounter deaths cannot complete before the chamber exit".into()
                        );
                    }
                    if !transitions.insert(&counter.key) {
                        return Err("authored kill binding collision".into());
                    }
                    continue;
                }
                let (key, owner, storage) = match &stage.trigger {
                    Trigger::Kill { .. }
                    | Trigger::Collect { .. }
                    | Trigger::TerrainUse { .. }
                    | Trigger::DoorUse { .. }
                    | Trigger::Hit { .. }
                    | Trigger::TaskBoardUse { .. } => {
                        continue;
                    }
                    Trigger::NpcDialogue { callback, .. } | Trigger::CarriedUse { callback } => {
                        super::reward_callbacks::validate_callbacks(std::slice::from_ref(
                            callback.as_ref(),
                        ))?;
                        if !callback.participants.is_empty()
                            || !callback.state_ops.is_empty()
                            || matches!(&stage.trigger, Trigger::NpcDialogue { .. })
                                != callback.carried_item.is_none()
                        {
                            return Err("authored dialogue/carried trigger mismatch".into());
                        }
                        (&callback.key, &callback.quest, &callback.storage)
                    }
                    Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                        super::world_callbacks::validate_callbacks(std::slice::from_ref(
                            callback.as_ref(),
                        ))?;
                        let expected = if matches!(&stage.trigger, Trigger::MapUse { .. }) {
                            super::world_callbacks::Trigger::Use
                        } else {
                            super::world_callbacks::Trigger::StepIn
                        };
                        if callback.trigger != expected {
                            return Err("authored world trigger mismatch".into());
                        }
                        if callback
                            .operations()
                            .any(|operation| !tracks.contains(&operation.track))
                        {
                            return Err("authored foreign clock track".into());
                        }
                        (&callback.key, &callback.quest, &callback.storage)
                    }
                };
                if owner != &quest.quest
                    || !transitions.insert(key)
                    || (storage.is_empty()
                        && !stage.is_native_encounter()
                        && !super::world_contributions::is_stateless_contribution(stage)
                        && !matches!(&stage.trigger,
                            Trigger::MapUse { callback } | Trigger::StepIn { callback }
                            if callback.operation_count() > 0))
                    || storage.iter().any(|s| {
                        !tracks.contains(&s.track)
                            || quest
                                .tracks
                                .iter()
                                .find(|t| t.key == s.track)
                                .is_none_or(|t| {
                                    s.minimum < t.minimum
                                        || s.maximum > t.maximum
                                        || !(t.minimum..=t.maximum).contains(&s.set)
                                })
                    })
                {
                    return Err("authored foreign/unbounded stage".into());
                }
            }
        }
        Ok(())
    }

    /// Compose explicit bindings with existing state. Every binding contributes to its quest hash.
    pub fn attach(&self, base: &QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
        let mut normalized = self.clone();
        for quest in &mut normalized.quests {
            for stage in &mut quest.stages {
                match &mut stage.trigger {
                    Trigger::NpcDialogue {
                        callback,
                        alternatives,
                    } => {
                        callback.completes = stage.completes;
                        for other in alternatives {
                            other.completes = stage.completes;
                        }
                    }
                    Trigger::CarriedUse { callback } => {
                        callback.completes = stage.completes;
                    }
                    Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                        callback.completes = stage.completes;
                    }
                    _ => {}
                }
            }
        }
        normalized.attach_normalized(base)
    }
    fn lower_state(&self, base: &QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
        let mut tracks: Vec<_> = base.tracks.values().cloned().collect();
        let mut transitions: Vec<_> = base.transitions.values().cloned().collect();
        for quest in &self.quests {
            for t in &quest.tracks {
                shared_tracks::insert(
                    &mut tracks,
                    QuestTrack {
                        key: t.key.clone(),
                        quest: quest.quest.clone(),
                        initial: t.initial,
                        min: t.minimum,
                        max: t.maximum,
                    },
                )?;
            }
            if let Some(occurrence) = &quest.occurrence {
                transitions.push(occurrence.transition()?);
            }
            for stage in &quest.stages {
                if stage.is_native_encounter() {
                    continue;
                }
                for mut transition in stage.transitions(&quest.quest)? {
                    if let Some(occurrence) = &quest.occurrence {
                        occurrence.qualify(&mut transition);
                    }
                    transitions.push(transition);
                }
            }
        }
        QuestStateCatalogue::new(base.content_revision.clone(), tracks, transitions)
            .map_err(|error| format!("{error:?}"))
    }

    // Historical callback geometry may differ from the current route. Use the
    // retained document only to reconstruct its save hash and absent defaults.
    fn predecessor_state(&self, base: &QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
        let mut previous = self.lower_state(base)?;
        for quest in &self.quests {
            let before = previous
                .hashes
                .get_mut(&quest.quest)
                .ok_or("authored predecessor hash")?;
            *before = finish_authored_hash(authored_hasher(*before, base, quest), quest)?;
        }
        super::published_quest_pins::retain_authored_predecessors(&mut previous);
        Ok(previous)
    }

    fn attach_normalized(&self, base: &QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
        self.validate()?;
        if self.quests.is_empty() {
            // An empty addition must retain the existing immutable binding witnesses.
            return Ok(base.clone());
        }
        if let Some(evidence) = &base.native_recipe_evidence {
            evidence.verify(self)?;
        }
        let mut catalogue = self.lower_state(base)?;
        if base.authored_bindings.is_some() {
            return Err("compose all authored bindings in one immutable set".into());
        }
        for callback in self.reward_callbacks() {
            super::reward_callbacks::validate_receipt_predicates(&catalogue, callback)?;
        }
        catalogue.npc_legacy = base.npc_legacy.clone();
        catalogue.native_recipe_evidence = base.native_recipe_evidence.clone();
        catalogue.predecessors = base.predecessors.clone();
        for (key, hash) in &base.hashes {
            if !self.quests.iter().any(|quest| &quest.quest == key) {
                catalogue.hashes.insert(key.clone(), *hash);
            }
        }
        for quest in &self.quests {
            let before = catalogue
                .hashes
                .get_mut(&quest.quest)
                .ok_or("authored quest hash")?;
            let digest = authored_hasher(*before, base, quest);
            let stampede_predecessor = stampede_pre_refresh_binding(quest)
                .map(|previous| serde_json::to_vec(&previous))
                .transpose()
                .map_err(|error| error.to_string())?
                .map(|bytes| super::NpcDefinitionPredecessor {
                    hash: digest.clone().chain_update(bytes).finalize().into(),
                    defaults: Default::default(),
                });
            *before = finish_authored_hash(digest, quest)?;
            if matches!(
                quest.quest.as_str(),
                "oteryn:quest.the_new_frontier_quest"
                    | "oteryn:quest.the_shattered_isles_quest"
                    | "oteryn:quest.forgotten_knowledge_quest"
            ) {
                // Existing NPC programs already wrote tracks in the published
                // catalogue. Preserve explicit progress and use the new route's
                // zero when the old donor default was an absent -1.
                let mut accepted = catalogue
                    .predecessors
                    .remove(&quest.quest)
                    .unwrap_or_default();
                if let Some((hash, defaults)) = catalogue.npc_legacy.remove(&quest.quest) {
                    accepted.push(super::NpcDefinitionPredecessor { hash, defaults });
                }
                if let Some(hash) = base.definition_hash(&quest.quest) {
                    accepted.push(super::NpcDefinitionPredecessor {
                        hash,
                        defaults: base
                            .tracks
                            .values()
                            .filter(|track| track.quest == quest.quest)
                            .map(|track| (track.key.clone(), track.initial))
                            .collect(),
                    });
                }
                for predecessor in &mut accepted {
                    predecessor.defaults.retain(|key, initial| {
                        catalogue.track(key).is_some_and(|track| {
                            track.quest == quest.quest && (track.min..=track.max).contains(initial)
                        })
                    });
                }
                catalogue.predecessors.insert(quest.quest.clone(), accepted);
                continue;
            }
            // Ape City, Beregar and Paradox retain their source NPC programs and
            // their exact absent-value adapters alongside the authored world routes.
            if !matches!(
                quest.quest.as_str(),
                "oteryn:quest.the_ape_city_quest"
                    | "oteryn:quest.the_hidden_city_of_beregar_quest"
                    | "oteryn:quest.the_paradox_tower_quest"
            ) {
                catalogue.npc_legacy.remove(&quest.quest);
            }
            if quest.quest != super::dreamer_fire_bug::QUEST {
                catalogue.predecessors.remove(&quest.quest);
            }
            if quest.quest == "oteryn:quest.pilgrimage_of_ashes" {
                // The visit-only route used the same track and stage values.
                // Preserve completed saves and let unfinished pilgrims retain their stops.
                catalogue.predecessors.insert(
                    quest.quest.clone(),
                    vec![super::NpcDefinitionPredecessor {
                        hash: super::published_quest_pins::hash(
                            b"0ade3e6fa8048134c119ece949eb80c9807bc4a8b6131d131a48c59125ee1790",
                        ),
                        defaults: Default::default(),
                    }],
                );
            }
            if let Some(previous) = stampede_predecessor {
                catalogue
                    .predecessors
                    .insert(quest.quest.clone(), vec![previous]);
            }
            if quest.quest == "oteryn:quest.authored.a_pirate_s_death_to_me" {
                let starter = quest
                    .stages
                    .iter()
                    .find(|stage| stage.key == "s1")
                    .ok_or("published Pirate starter missing")?;
                let transition = starter.transition(&quest.quest)?;
                let track_key = transition
                    .effects
                    .first()
                    .ok_or("Pirate starter track")?
                    .track
                    .clone();
                let track = catalogue.track(&track_key).ok_or("Pirate starter track")?;
                let mut predecessor = quest.clone();
                predecessor.stages.retain(|stage| stage.key == "s1");
                predecessor.tracks.retain(|track| track.key == track_key);
                let definition = super::definition_hash(
                    &quest.quest,
                    &[(track_key.clone(), track.clone())].into(),
                    &[(transition.key.clone(), transition)].into(),
                );
                let mut digest = Sha256::new()
                    .chain_update(definition)
                    .chain_update(b"authored-native-bindings-v1");
                if let Some(previous) = base.definition_hash(&quest.quest) {
                    digest.update(previous);
                }
                digest.update(serde_json::to_vec(&predecessor).map_err(|error| error.to_string())?);
                catalogue.predecessors.insert(
                    quest.quest.clone(),
                    vec![super::NpcDefinitionPredecessor {
                        hash: digest.finalize().into(),
                        defaults: [(track_key.clone(), track.initial)].into(),
                    }],
                );
            }
            // The first Threatened Dreams bindings extend the published NPC
            // route. Shared-track and transition validation above preserves its
            // original state and defaults, including in-progress characters.
            if quest.quest == "oteryn:quest.threatened_dreams_quest"
                && let Some(hash) = base.definition_hash(&quest.quest)
            {
                catalogue.predecessors.insert(
                    quest.quest.clone(),
                    vec![super::NpcDefinitionPredecessor {
                        hash,
                        defaults: base
                            .tracks
                            .values()
                            .filter(|track| track.quest == quest.quest)
                            .map(|track| (track.key.clone(), track.initial))
                            .collect(),
                    }],
                );
            }
            let predecessor = match quest.quest.as_str() {
                "oteryn:quest.authored.asura_palace_quest"
                    if quest.stages.iter().any(|stage| stage.key == "orchid-kill") =>
                {
                    Some(
                        serde_json::from_slice(include_bytes!(
                            "../../../../../content/quests/authoring/asura-palace-predecessor.json"
                        ))
                        .map_err(|error| error.to_string())?,
                    )
                }
                super::bewitched::QUEST
                    if quest.stages.iter().any(super::bewitched::ingredient_stage) =>
                {
                    let mut previous = quest.clone();
                    previous
                        .stages
                        .retain(|stage| !super::bewitched::ingredient_stage(stage));
                    previous
                        .tracks
                        .retain(|track| !super::bewitched::ingredient_track(&track.key));
                    Some(Self {
                        schema: self.schema,
                        quests: vec![previous],
                    })
                }
                _ => None,
            };
            if let Some(predecessor) = predecessor {
                let previous = predecessor.predecessor_state(base)?;
                let hash = previous
                    .definition_hash(&quest.quest)
                    .ok_or("authored predecessor hash")?;
                let accepted = catalogue
                    .predecessors
                    .entry(quest.quest.clone())
                    .or_default();
                for predecessor in base
                    .predecessors
                    .get(&quest.quest)
                    .into_iter()
                    .flatten()
                    .chain(
                        previous
                            .predecessors
                            .get(&quest.quest)
                            .into_iter()
                            .flatten(),
                    )
                {
                    if !accepted.iter().any(|entry| entry.hash == predecessor.hash) {
                        accepted.push(predecessor.clone());
                    }
                }
                if !accepted.iter().any(|entry| entry.hash == hash) {
                    accepted.push(super::NpcDefinitionPredecessor {
                        hash,
                        defaults: previous
                            .tracks
                            .values()
                            .filter(|track| track.quest == quest.quest)
                            .map(|track| (track.key.clone(), track.initial))
                            .collect(),
                    });
                }
            }
            // Dreamer's Challenge keeps its published predecessors and the
            // published route; tracks the journey adds start at their initial values.
            if quest.quest == super::dreamer_fire_bug::QUEST
                && let Some(hash) = base.definition_hash(&quest.quest)
            {
                catalogue
                    .predecessors
                    .entry(quest.quest.clone())
                    .or_default()
                    .push(super::NpcDefinitionPredecessor {
                        hash,
                        defaults: quest
                            .tracks
                            .iter()
                            .filter(|track| !base.tracks.contains_key(&track.key))
                            .map(|track| (track.key.clone(), track.initial))
                            .collect(),
                    });
            }
        }
        let mut world = super::world_callbacks::load()?;
        if self.world_callbacks().any(|callback| {
            callback.key == super::dreamer_death_ring::JOURNEY_RESET
                && super::dreamer_death_ring::shared_reset(callback)
        }) {
            world.retain(|callback| callback.key != super::dreamer_death_ring::RESET);
        }
        world.extend(self.world_callbacks().cloned());
        if world.len() > MAX_COMPOSED_WORLD_CALLBACKS
            || world.iter().map(|c| &c.key).collect::<BTreeSet<_>>().len() != world.len()
        {
            return Err("authored/base world binding collision or bound".into());
        }
        let gated_world_operations =
            super::admission_binding::gated_world_operations(self.world_callbacks())?;
        let rewards = super::reward_callbacks::compose_callbacks(self)?;
        catalogue.authored_bindings = Some(std::sync::Arc::new(RuntimeBindings {
            source: self.clone(),
            world,
            gated_world_operations,
            rewards,
        }));
        Ok(catalogue)
    }

    pub fn reward_callbacks(&self) -> impl Iterator<Item = &RewardCallback> {
        self.quests.iter().flat_map(|q| {
            q.occurrence
                .iter()
                .map(Occurrence::restart)
                .chain(q.stages.iter().flat_map(|s| s.trigger.reward_callbacks()))
        })
    }
    pub fn world_callbacks(&self) -> impl Iterator<Item = &Callback> {
        self.quests
            .iter()
            .flat_map(|q| &q.stages)
            .filter_map(|s| match &s.trigger {
                Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                    Some(callback.as_ref())
                }
                _ => None,
            })
    }
}

// World and reward transitions exclude citations from their effect hashes. Only the
// serialized authored binding changed when the Stampede region citation was refreshed.
fn stampede_pre_refresh_binding(quest: &BoundQuest) -> Option<BoundQuest> {
    const CURRENT: &str = "content/world/placements/region-z07-x128-y127.b3:sha256:d573663d82fd23e3b8a80a4ff5eff3649ed5fc679101322486a1e7caabdc1270";
    const PREVIOUS: &str = "content/world/placements/region-z07-x128-y127.b3:sha256:efe19bb99a5dc32cdf68813184f9965f3c3e2fa3500be021fdc9207e2ff96faa";
    if quest.quest != "oteryn:quest.stampede_mini_world_change" {
        return None;
    }
    let mut previous = quest.clone();
    let [entry, _, collector] = previous.stages.as_mut_slice() else {
        return None;
    };
    let (
        Trigger::StepIn { callback: world },
        Trigger::NpcDialogue {
            callback: reward, ..
        },
    ) = (&mut entry.trigger, &mut collector.trigger)
    else {
        return None;
    };
    for sources in [
        &mut previous.sources,
        &mut world.sources,
        &mut reward.sources,
    ] {
        *sources
            .iter_mut()
            .find(|source| source.as_str() == CURRENT)? = PREVIOUS.into();
    }
    Some(previous)
}

impl Stage {
    /// Match the source operation before lowering it into a hashed transition.
    pub(super) fn owns_transition(&self, key: &str) -> bool {
        match &self.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => callback.key == key || alternatives.iter().any(|other| other.key == key),
            Trigger::CarriedUse { callback } => callback.key == key,
            Trigger::MapUse { callback } | Trigger::StepIn { callback } => callback.key == key,
            Trigger::Kill { counter } => counter.key == key,
            Trigger::Hit { objective } => objective.key == key,
            Trigger::Collect { collection } => collection.key == key,
            Trigger::TerrainUse { usage } => usage.key == key,
            Trigger::TaskBoardUse { usage } => usage.key == key,
            Trigger::DoorUse { usage } => usage.key == key,
        }
    }

    /// Native entry mutates the physical owner atomically and grants no quest value.
    pub(in crate::quest) fn is_native_encounter(&self) -> bool {
        matches!(&self.trigger, Trigger::MapUse { callback }
            if !self.completes && callback.storage.is_empty() && callback.operation_count() == 0
                && callback.effects.encounter.as_ref().is_some_and(|encounter| encounter.timing.is_none()))
    }
    /// All exact operations registered for this stage share one ownership boundary.
    pub(in crate::quest) fn transitions(
        &self,
        quest: &str,
    ) -> Result<Vec<QuestTransition>, String> {
        let mut transitions = vec![self.transition(quest)?];
        if let Trigger::NpcDialogue { alternatives, .. } = &self.trigger {
            for callback in alternatives {
                let mut transition = super::reward_callbacks::primary_transition(callback)?;
                transition.completes = self.completes;
                transitions.push(transition);
            }
        }
        Ok(transitions)
    }

    pub(in crate::quest) fn transition(&self, quest: &str) -> Result<QuestTransition, String> {
        let mut transition = match &self.trigger {
            Trigger::NpcDialogue { callback, .. } | Trigger::CarriedUse { callback } => {
                super::reward_callbacks::primary_transition(callback)?
            }
            Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                super::world_callbacks::primary_transition(callback)?
            }
            Trigger::Kill { counter } => QuestTransition {
                key: counter.key.clone(),
                quest: quest.into(),
                effects: counter.effects(),
                completes: self.completes,
                experience: None,
                world_change: counter.world_change.clone(),
            },
            Trigger::Hit { objective } => objective.transition(quest, self.completes),
            Trigger::Collect { collection } => collection.transition(quest, self.completes)?,
            Trigger::TerrainUse { usage } => usage.transition(quest, self.completes)?,
            Trigger::DoorUse { usage } => usage.transition(quest, self.completes)?,
            Trigger::TaskBoardUse { usage } => usage.transition(quest, self.completes)?,
        };
        transition.completes = self.completes;
        Ok(transition)
    }
}

fn authored_hasher(hash: [u8; 32], base: &QuestStateCatalogue, quest: &BoundQuest) -> Sha256 {
    let mut digest = Sha256::new()
        .chain_update(hash)
        .chain_update(b"authored-native-bindings-v1");
    if let Some(previous) = base.hashes.get(&quest.quest) {
        digest.update(previous);
    }
    digest
}

fn finish_authored_hash(digest: Sha256, quest: &BoundQuest) -> Result<[u8; 32], String> {
    let bytes = serde_json::to_vec(quest).map_err(|error| error.to_string())?;
    Ok(digest.chain_update(bytes).finalize().into())
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && value.bytes().any(|b| b != b'0')
}

#[cfg(test)]
mod asura_palace_tests;

#[cfg(test)]
mod actor_admission_tests;

#[cfg(test)]
mod collection_tests;

#[cfg(test)]
mod composition_tests;

#[cfg(test)]
mod encounter_source_tests;
#[cfg(test)]
mod kissing_a_pig_tests;
#[cfg(test)]
mod occurrence_tests;

#[cfg(test)]
mod qbind_budget_tests;

impl Trigger {
    fn reward_callbacks(&self) -> impl Iterator<Item = &RewardCallback> {
        let (first, others): (Option<&RewardCallback>, &[RewardCallback]) = match self {
            Self::NpcDialogue {
                callback,
                alternatives,
            } => (Some(callback.as_ref()), alternatives),
            Self::CarriedUse { callback } => (Some(callback.as_ref()), &[]),
            _ => (None, &[]),
        };
        first.into_iter().chain(others.iter())
    }
}

#[cfg(test)]
mod hit_tests;

#[cfg(test)]
mod child_of_destiny_tests;

#[cfg(test)]
mod terrain_use_tests;

#[cfg(test)]
mod door_use_tests;

#[cfg(test)]
mod collector_delivery_tests;

#[cfg(test)]
mod task_board_use_tests;

#[cfg(test)]
mod tests;

/// The quest definition documents compiled alongside the native bindings.
#[cfg(any(test, feature = "test-support"))]
pub fn compiled_quest_documents() -> impl Iterator<Item = (&'static str, &'static str)> {
    embedded::quest_documents()
}
