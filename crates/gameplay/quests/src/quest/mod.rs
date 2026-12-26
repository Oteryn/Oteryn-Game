//! The quest state catalogue (QUEST-STATE-0 §3, §4, §6 and §9; QUEST-STATE-1).
//!
//! [`QuestStateCatalogue`] holds, for one content revision, every quest's tracks (Oteryn key,
//! owner quest, initial value, `[min, max]`) and transitions (key, quest, at most
//! [`QUESTSTATE0_RL_02`] effects on that quest's own tracks, `completes`), and each quest's
//! `definition_hash` over its tracks and transitions only (a transition's `experience` reward
//! included), never its journal text (§6; QUEST-GATE-0 §5.5). Tests build it in code; [`loader`]
//! loads the lowered quest content into it (QUEST-LOWER-1).
//!
//! [`QuestStateCatalogue::evaluate`] is the pure §4 validation of one transition against the
//! values the writer read under lock: the closed `from` comparisons, then `SET`, exact `SET_IF`, checked `ADD`
//! and `SET_NOW` (database transaction time, never a node clock), each within the track's
//! bounds. It writes nothing; `durability::quest_state` owns the transaction.
//!
//! [`predicate`] is the read-only §7 predicate API over the session's copy (QUEST-PRED-1).
//!
//! This module depends on `std` and `sha2` only, and [`loader`] on `serde` and `serde_json`.

#[cfg(test)]
mod aggregate_completion_tests;

pub mod admission_binding;

// Source qualification only: the coordinator retained new NPC execution in
// Left out. These evaluators are not a second production conversation adapter.
pub mod arena_completion;
pub mod authored_bindings;
pub mod autumn_vintage;
pub mod barbarian_arena;
pub mod barbarian_mead;
#[cfg(test)]
pub mod batch3_a;
pub mod bewitched;
pub mod callback_gates;
mod callback_permits;
pub mod capture_pickup;
pub mod carried_demand;
pub mod carried_step;
pub mod children_puzzle;
pub mod classic_dialogue;
pub mod classic_talk;
pub mod committed_actions;
pub mod completion_sets;
#[cfg(test)]
mod composed_capture_tests;
pub mod creature_steps;
pub mod crystal_warlord;
pub mod cults_of_tibia;
pub mod dark_trails;
pub mod death_objectives;
pub mod deepling_boss_access;
mod definition_pins;
mod definition_predecessors;
pub mod distinct_targets;
pub mod dreamer_carrot;
pub mod dreamer_death_ring;
pub mod dreamer_fire_bug;
pub mod dreamer_puzzles;
pub mod elemental_arrival;
pub mod elemental_spheres;
pub mod elvenbane;
mod embedded_catalogues;
pub mod entry_cooldowns;
pub mod falcon;
pub mod fire_feathered_native;
pub mod first_pull;
pub mod goblin_merchant;
pub mod grave_danger;
pub mod grizzly_adams;
pub mod ground_stack;
pub mod harm_wards;
pub mod hero_of_bounac;
pub mod hive_access;
#[path = "batch3_a/hot_cuisine.rs"]
pub mod hot_cuisine;
pub mod ice_islands_seals;
pub mod ice_seal_paint;
pub mod isle_of_evil;
pub mod item_disguises;
pub mod kill_objectives;
pub mod koshei_amulet;
pub mod last_creep_native;
pub mod lightbearer;
pub mod lions_rock;
pub mod liquid_black;
pub mod live_targets;
pub mod loader;
pub mod log;
#[cfg(test)]
mod m07_offering_counter_tests;
pub mod make_believe;
pub mod map_marks;
mod mechanic_tables;
pub mod monk_shrines;
pub mod native_kill_goals;
pub mod native_kills;
pub mod native_rules;
pub mod nimmersatt;
pub mod npc_magic;
pub mod npc_rules;
pub mod pick_quest;
pub mod planegazer_finale;
pub mod podzilla;
mod published_quest_pins;
#[cfg(test)]
mod quest_integrity_tests;
pub mod quest_scripts;
mod quests_2_focus;
pub mod reward_callbacks;
pub mod rotten_blood;
pub mod rottin_walls;
pub mod schrodinger_island;
pub mod sea_serpent;
pub mod shards_laboratory;
pub mod shared_switches;
pub mod shared_world_progress;
pub mod side_passages;
pub mod soul_war;
pub mod soul_war_dialogue;
pub mod source_deaths;
pub mod source_world_objects;
pub mod spike_visits;
pub mod staggers;
pub mod step_hazards;
mod targuna_arrival;
pub mod targuna_ram;
pub mod task_board;
pub mod threatened_dreams;
pub mod timers;
pub mod top_of_the_city;
pub mod unnatural_selection;
pub mod use_starts;
pub mod venore_predecessor;
pub mod world_callbacks;
pub mod world_change_journals;
pub mod world_contributions;
mod world_requirement_key;
pub mod wrath_sleeping_dragon;

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};

pub mod predicate;

/// `QUESTSTATE0-RL-01`: tracks per Character.
pub const QUESTSTATE0_RL_01: usize = 4096;
/// `QUESTSTATE0-RL-02`: effects per atomic transition (migration 1600).
pub const QUESTSTATE0_RL_02: usize = 16;
/// `QUESTSTATE0-RL-04`: request binding bytes.
pub const QUESTSTATE0_RL_04: usize = 1024;
/// `QUESTSTATE0-RL-05`: quest states per Character.
pub const QUESTSTATE0_RL_05: usize = 1024;
/// `QUESTSTATE0-RL-06`: bytes per track, quest or transition key.
pub const QUESTSTATE0_RL_06: usize = 128;
/// `QUESTSTATE0-RL-07`: pending obligations per Character (`PENDING` and `WAITING_MIGRATION`).
pub const QUESTSTATE0_RL_07: usize = 64;
/// `QUESTSTATE0-RL-08`: the runtime copy of one online Character.
pub const QUESTSTATE0_RL_08_TRACKS: usize = 4096;
pub const QUESTSTATE0_RL_08_STATES: usize = 1024;
/// `QUESTGATE0-RL-05`: experience per transition (QUEST-GATE-0 §5.5, §12).
pub const QUESTGATE0_RL_05: i64 = 100_000_000;
/// `QUESTGATE0-RL-10`: pending quest XP obligations per Character (QUEST-GATE-0 §5.5).
pub const QUESTGATE0_RL_10: usize = 16;

const KEY_PREFIX: &str = "oteryn:";
const DEFINITION_HASH_VERSION: u8 = 2;

/// QUEST-FINISH owner scope: Dawnport is reference data; Newhaven owns the start.
#[must_use]
pub(super) fn in_runtime_scope(quest: &str) -> bool {
    quest != "oteryn:quest.dawnport_quest"
}

/// An Oteryn key (§13.2): `oteryn:` and a non-empty tail of `[A-Za-z0-9._:/-]`, at most
/// [`QUESTSTATE0_RL_06`] bytes. A source key never reaches the store.
#[must_use]
pub fn valid_quest_key(key: &str) -> bool {
    key.len() <= QUESTSTATE0_RL_06
        && key.strip_prefix(KEY_PREFIX).is_some_and(|tail| {
            !tail.is_empty()
                && tail
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._:/-".contains(&byte))
        })
}

/// One quest-owned integer track (D34, §3). No stored row reads as `initial`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestTrack {
    pub key: String,
    pub quest: String,
    pub initial: i64,
    pub min: i64,
    pub max: i64,
}

/// The closed `from` comparisons of §4, on the locked value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestComparison {
    Any,
    Eq(i64),
    Ne(i64),
    Lt(i64),
    Le(i64),
    Gt(i64),
    Ge(i64),
    /// `in [a, b]`, both ends included.
    Between(i64, i64),
    /// `elapsed >= s`: database time minus the value, in seconds.
    ElapsedAtLeast(i64),
    /// A previously initialized timestamp whose nonnegative elapsed time is strictly below the bound.
    ElapsedLessThan(i64),
    /// The transaction time falls in the configured annual event.
    InAnnualWindow {
        start: (u8, u8),
        end: (u8, u8),
    },
    /// The current annual event has a later opening than the saved claim.
    NewAnnualWindow {
        start: (u8, u8),
        end: (u8, u8),
    },
}

impl QuestComparison {
    fn holds(self, value: i64, now: i64) -> bool {
        match self {
            Self::Any => true,
            Self::Eq(other) => value == other,
            Self::Ne(other) => value != other,
            Self::Lt(other) => value < other,
            Self::Le(other) => value <= other,
            Self::Gt(other) => value > other,
            Self::Ge(other) => value >= other,
            Self::Between(low, high) => (low..=high).contains(&value),
            Self::ElapsedAtLeast(seconds) => {
                i128::from(now) - i128::from(value) >= i128::from(seconds)
            }
            Self::InAnnualWindow { start, end } => {
                npc_rules::calendar::valid_window(start, end)
                    && npc_rules::calendar::within(now, start, end).unwrap_or(false)
            }
            Self::NewAnnualWindow { start, end } => {
                npc_rules::calendar::new_annual_window(value, now, start, end)
            }
            Self::ElapsedLessThan(seconds) => {
                seconds > 0
                    && value > 0
                    && now >= value
                    && i128::from(now) - i128::from(value) < i128::from(seconds)
            }
        }
    }

    fn encode(self, out: &mut Vec<u8>) {
        let (tag, values): (u8, &[i64]) = match &self {
            Self::Any => (0, &[]),
            Self::Eq(value) => (1, std::slice::from_ref(value)),
            Self::Ne(value) => (2, std::slice::from_ref(value)),
            Self::Lt(value) => (3, std::slice::from_ref(value)),
            Self::Le(value) => (4, std::slice::from_ref(value)),
            Self::Gt(value) => (5, std::slice::from_ref(value)),
            Self::Ge(value) => (6, std::slice::from_ref(value)),
            Self::Between(low, high) => {
                out.push(7);
                out.extend_from_slice(&low.to_be_bytes());
                out.extend_from_slice(&high.to_be_bytes());
                return;
            }
            Self::ElapsedAtLeast(value) => (8, std::slice::from_ref(value)),
            Self::ElapsedLessThan(value) => (9, std::slice::from_ref(value)),
            Self::InAnnualWindow { start, end } => {
                out.extend_from_slice(&[11, start.0, start.1, end.0, end.1]);
                return;
            }
            Self::NewAnnualWindow { start, end } => {
                out.extend_from_slice(&[10, start.0, start.1, end.0, end.1]);
                return;
            }
        };
        out.push(tag);
        for value in values {
            out.extend_from_slice(&value.to_be_bytes());
        }
    }
}

/// The closed effect kinds of §4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestEffectKind {
    Set(i64),
    /// Replace only an exact locked value; other values remain unchanged.
    SetIf {
        equals: i64,
        value: i64,
    },
    /// Raise a locked value to this floor, preserving already higher progress.
    RaiseTo(i64),
    /// The same monotone operation pinned to its physical admission terms.
    RaiseToWithBinding {
        value: i64,
        binding: [u8; 32],
    },
    /// Set a value while pinning cross-owner admission terms (PC3 f673adfeb).
    SetWithBinding {
        value: i64,
        binding: [u8; 32],
    },
    /// Checked `i64` addition.
    Add(i64),
    /// Checked addition, then a floor; used by source counters with an unset sentinel.
    AddAtLeast {
        delta: i64,
        minimum: i64,
    },
    /// Crystal hunt journals start at stage two on the first kill and stop at completion.
    HuntMissionProgress {
        kill_counter: u8,
        maximum: u16,
    },
    /// Checked addition while pinning physical admission terms.
    AddWithBinding {
        delta: i64,
        binding: [u8; 32],
    },
    /// The database transaction time, in Unix seconds.
    SetNow,
    /// The same database transaction clock, pinned to physical admission terms.
    SetNowWithBinding {
        binding: [u8; 32],
    },
    /// Advance a bound per-use reward clock if due, preserving it during cooldown.
    AdvanceRewardClock {
        binding: [u8; 32],
    },
    /// A source `computed: expression` effect with no closed kind yet: its transition is
    /// `NOT_SUPPORTED` until an amendment adds one (§4).
    Computed,
    /// A source-specific bounded rule over its complete locked snapshot.
    Native(native_rules::NativeRule),
    /// Preserve this track until another effect's original locked value reaches a threshold.
    /// Reused from questpc3 262618b3; the index remains inside this transition.
    SetWhenAtLeast {
        other_effect: u8,
        minimum: i64,
        value: i64,
    },
}

impl QuestEffectKind {
    fn encode(self, out: &mut Vec<u8>) {
        match self {
            Self::Set(value) => {
                out.push(1);
                out.extend_from_slice(&value.to_be_bytes());
            }
            Self::RaiseTo(value) => {
                out.push(9);
                out.extend_from_slice(&value.to_be_bytes());
            }
            Self::RaiseToWithBinding { value, binding } => {
                out.push(10);
                out.extend_from_slice(&value.to_be_bytes());
                out.extend_from_slice(&binding);
            }
            Self::SetWithBinding { value, binding } => {
                out.push(7);
                out.extend_from_slice(&value.to_be_bytes());
                out.extend_from_slice(&binding);
            }
            Self::Add(value) => {
                out.push(2);
                out.extend_from_slice(&value.to_be_bytes());
            }
            Self::SetIf { equals, value } => {
                out.push(6);
                out.extend_from_slice(&equals.to_be_bytes());
                out.extend_from_slice(&value.to_be_bytes());
            }
            Self::AddAtLeast { delta, minimum } => {
                // Main owns tag12 for its published bound transaction clock.
                out.push(13);
                out.extend_from_slice(&delta.to_be_bytes());
                out.extend_from_slice(&minimum.to_be_bytes());
            }
            Self::HuntMissionProgress {
                kill_counter,
                maximum,
            } => {
                out.extend_from_slice(&[14, kill_counter]);
                out.extend_from_slice(&maximum.to_be_bytes());
            }
            Self::AddWithBinding { delta, binding } => {
                out.push(8);
                out.extend_from_slice(&delta.to_be_bytes());
                out.extend_from_slice(&binding);
            }
            Self::SetNow => out.push(3),
            Self::SetNowWithBinding { binding } => {
                // Tag 11 already belongs to SetWhenAtLeast on this published base.
                out.push(12);
                out.extend_from_slice(&binding);
            }
            Self::AdvanceRewardClock { binding } => {
                // Tag 14 already belongs to HuntMissionProgress on this base.
                out.push(15);
                out.extend_from_slice(&binding);
            }
            Self::Computed => out.push(4),
            Self::Native(rule) => {
                out.push(5);
                rule.encode(out);
            }
            Self::SetWhenAtLeast {
                other_effect,
                minimum,
                value,
            } => {
                out.extend_from_slice(&[11, other_effect]);
                out.extend_from_slice(&minimum.to_be_bytes());
                out.extend_from_slice(&value.to_be_bytes());
            }
        }
    }
}

/// One effect of a transition: `{track_key, from, effect}` (§4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestEffect {
    pub track: String,
    pub from: QuestComparison,
    pub effect: QuestEffectKind,
}

/// One named transition (D35, §4): effects on tracks of its own quest only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestTransition {
    pub key: String,
    pub quest: String,
    pub effects: Vec<QuestEffect>,
    pub completes: bool,
    /// `experience: n` (QUEST-GATE-0 §5.5): `1 <= n <=` [`QUESTGATE0_RL_05`], awarded through a
    /// quest XP obligation written by the committing transition. In the definition hash: a reward
    /// edit is a `REVISION_MISMATCH` for players in progress, like any transition edit (§6).
    pub experience: Option<i64>,
    /// Current global occurrence required by this transition. Rechecked under the durable fence.
    pub world_change: Option<String>,
}

/// Why a transition writes nothing (§4 "Validation").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestRefusal {
    /// A `from` comparison does not hold on the locked value.
    StageMismatch,
    /// Cael is still reading the last delivered tome.
    TomeDeliveryCooldown,
    /// A source entrance proved absence of its carried offering.
    SourceOfferingMissing,
    /// A carried source offering exists, but current Premium admission denied entry.
    SourceOfferingPremiumRequired,
    RewardInventoryFull,
    RewardTooHeavy,
    /// The quest state is pinned to another definition hash (§6).
    RevisionMismatch,
    /// A result leaves the track's bounds, or `ADD` overflows.
    OutOfRange,
    /// A `computed` effect has no closed kind yet.
    NotSupported,
    /// A first track or first quest state over `QUESTSTATE0-RL-01` or `-05`.
    CapacityExceeded,
}

impl QuestRefusal {
    /// The result code an obligation keeps (§5.4).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::StageMismatch
            | Self::TomeDeliveryCooldown
            | Self::SourceOfferingMissing
            | Self::RewardInventoryFull
            | Self::RewardTooHeavy
            | Self::SourceOfferingPremiumRequired => "STAGE_MISMATCH",
            Self::RevisionMismatch => "REVISION_MISMATCH",
            Self::OutOfRange => "OUT_OF_RANGE",
            Self::NotSupported => "NOT_SUPPORTED",
            Self::CapacityExceeded => "CAPACITY_EXCEEDED",
        }
    }
}

/// One effect's committed change: the value before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestTrackChange {
    pub track: String,
    pub before: i64,
    pub after: i64,
}

/// A catalogue that breaks a §4 or §9 rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestCatalogueError {
    InvalidKey(String),
    DuplicateKey(String),
    InvalidBounds(String),
    UnknownTrack(String),
    ForeignTrack(String),
    TooManyEffects(String),
    DuplicateEffectTrack(String),
    InvalidEffect(String),
    /// `experience` is zero, negative or over `QUESTGATE0-RL-05`: the quest is not admitted.
    InvalidExperience(String),
    InvalidContentRevision,
}

/// The tracks and transitions of one content revision, with each quest's definition hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestStateCatalogue {
    completion_sets: BTreeMap<String, completion_sets::CompletionSet>,
    content_revision: String,
    tracks: BTreeMap<String, QuestTrack>,
    transitions: BTreeMap<String, QuestTransition>,
    hashes: BTreeMap<String, [u8; 32]>,
    authored_bindings: Option<std::sync::Arc<authored_bindings::RuntimeBindings>>,
    npc_legacy: BTreeMap<String, ([u8; 32], BTreeMap<String, i64>)>,
    predecessors: BTreeMap<String, Vec<NpcDefinitionPredecessor>>,
    native_recipe_evidence: Option<std::sync::Arc<authored_bindings::embedded::RecipeEvidence>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NpcDefinitionPredecessor {
    hash: [u8; 32],
    defaults: BTreeMap<String, i64>,
}

impl QuestStateCatalogue {
    /// Check every key, bound and effect, and compute each quest's definition hash.
    pub fn new(
        content_revision: impl Into<String>,
        tracks: Vec<QuestTrack>,
        transitions: Vec<QuestTransition>,
    ) -> Result<Self, QuestCatalogueError> {
        use QuestCatalogueError as E;
        let content_revision = content_revision.into();
        if !valid_revision(&content_revision) {
            return Err(E::InvalidContentRevision);
        }
        let mut track_map = BTreeMap::new();
        for track in tracks {
            for key in [&track.key, &track.quest] {
                if !valid_quest_key(key) {
                    return Err(E::InvalidKey(key.clone()));
                }
            }
            if !(track.min <= track.initial && track.initial <= track.max) {
                return Err(E::InvalidBounds(track.key));
            }
            if track_map.contains_key(&track.key) {
                return Err(E::DuplicateKey(track.key));
            }
            track_map.insert(track.key.clone(), track);
        }
        let mut transition_map = BTreeMap::new();
        for transition in transitions {
            for key in [&transition.key, &transition.quest] {
                if !valid_quest_key(key) {
                    return Err(E::InvalidKey(key.clone()));
                }
            }
            if transition.effects.len() > QUESTSTATE0_RL_02 {
                return Err(E::TooManyEffects(transition.key));
            }
            if transition.effects.is_empty()
                && !transition.completes
                && !dreamer_fire_bug::shared_transition(&transition)
                && !dreamer_carrot::shared_transition(&transition)
                && !world_contributions::awash_transition(&transition)
                && !world_callbacks::shared_offerings::registered_transition(&transition)
                && !world_callbacks::shared_ritual::registered_transition(&transition)
                && !(((transition.key == "oteryn:quest-transition/worldchange/benevola/handover"
                    && transition.quest == "oteryn:quest/worldchange/benevola")
                    || transition.key.starts_with("oteryn:quest-reward/"))
                    && transition.experience.is_none())
            {
                return Err(E::InvalidEffect(transition.key));
            }
            if transition
                .world_change
                .as_ref()
                .is_some_and(|key| !world_requirement_key::valid(key))
            {
                return Err(E::InvalidEffect(transition.key));
            }
            if transition
                .experience
                .is_some_and(|experience| !(1..=QUESTGATE0_RL_05).contains(&experience))
            {
                return Err(E::InvalidExperience(transition.key));
            }
            if transition.effects.iter().any(|effect| {
                matches!(effect.effect, QuestEffectKind::Native(rule)
                    if !rule.valid_effects(&transition.quest, &transition.effects))
            }) {
                return Err(E::InvalidEffect(transition.key));
            }
            let mut seen = BTreeSet::new();
            for (index, effect) in transition.effects.iter().enumerate() {
                let Some(track) = track_map.get(&effect.track) else {
                    return Err(E::UnknownTrack(effect.track.clone()));
                };
                if track.quest != transition.quest {
                    return Err(E::ForeignTrack(effect.track.clone()));
                }
                if !seen.insert(effect.track.as_str()) {
                    return Err(E::DuplicateEffectTrack(effect.track.clone()));
                }
                let comparison_ok = match effect.from {
                    QuestComparison::Between(low, high) => low <= high,
                    QuestComparison::ElapsedAtLeast(seconds) => seconds >= 0,
                    QuestComparison::NewAnnualWindow { start, end }
                    | QuestComparison::InAnnualWindow { start, end } => {
                        npc_rules::calendar::valid_window(start, end)
                    }
                    QuestComparison::ElapsedLessThan(seconds) => {
                        (1..=366 * 24 * 60 * 60).contains(&seconds)
                    }
                    _ => true,
                };
                let effect_ok = match effect.effect {
                    QuestEffectKind::Set(value)
                    | QuestEffectKind::SetWithBinding { value, .. }
                    | QuestEffectKind::RaiseTo(value)
                    | QuestEffectKind::RaiseToWithBinding { value, .. } => {
                        (track.min..=track.max).contains(&value)
                    }
                    QuestEffectKind::SetIf { equals, value } => {
                        (track.min..=track.max).contains(&equals)
                            && (track.min..=track.max).contains(&value)
                    }
                    QuestEffectKind::SetWhenAtLeast {
                        other_effect,
                        value,
                        ..
                    } => {
                        usize::from(other_effect) < transition.effects.len()
                            && usize::from(other_effect) != index
                            && (track.min..=track.max).contains(&value)
                    }
                    QuestEffectKind::HuntMissionProgress {
                        kill_counter,
                        maximum,
                    } => {
                        maximum >= 2
                            && (track.min..=track.max).contains(&i64::from(maximum))
                            && transition
                                .effects
                                .get(usize::from(kill_counter))
                                .is_some_and(|counter| counter.effect == QuestEffectKind::Add(1))
                    }
                    QuestEffectKind::AdvanceRewardClock { .. } => {
                        matches!(effect.from, QuestComparison::ElapsedAtLeast(1..))
                    }
                    QuestEffectKind::AddAtLeast { minimum, .. } => {
                        (track.min..=track.max).contains(&minimum)
                    }

                    _ => true,
                };
                if !comparison_ok || !effect_ok {
                    return Err(E::InvalidEffect(transition.key.clone()));
                }
            }
            if transition_map.contains_key(&transition.key) {
                return Err(E::DuplicateKey(transition.key));
            }
            transition_map.insert(transition.key.clone(), transition);
        }
        // A restart is an explicit reset list, not permission to wipe every
        // track of a quest. Dependent progress must use the same World gate.
        for restart in transition_map.values().filter(|transition| {
            transition
                .key
                .starts_with(shared_world_progress::SAVE_EVENT_RESTART_PREFIX)
        }) {
            if restart.key != shared_world_progress::save_event_restart_key(&restart.quest)
                || restart.world_change.is_none()
                || restart.completes
                || restart.experience.is_some()
                || restart.effects.iter().any(|effect| {
                    effect.from != QuestComparison::Any
                        || track_map.get(&effect.track).is_none_or(|track| {
                            effect.effect != QuestEffectKind::Set(track.initial)
                        })
                })
            {
                return Err(E::InvalidEffect(restart.key.clone()));
            }
            for transition in transition_map
                .values()
                .filter(|transition| transition.quest == restart.quest)
            {
                if (transition.completes
                    || transition.effects.iter().any(|effect| {
                        restart
                            .effects
                            .iter()
                            .any(|reset| reset.track == effect.track)
                    }))
                    && transition.world_change != restart.world_change
                {
                    return Err(E::InvalidEffect(transition.key.clone()));
                }
            }
        }
        let quests: BTreeSet<&String> = track_map
            .values()
            .map(|track| &track.quest)
            .chain(transition_map.values().map(|transition| &transition.quest))
            .collect();
        let hashes = quests
            .into_iter()
            .map(|quest| {
                (
                    quest.clone(),
                    definition_hash(quest, &track_map, &transition_map),
                )
            })
            .collect();
        Ok(Self {
            content_revision,
            tracks: track_map,
            transitions: transition_map,
            hashes,
            completion_sets: BTreeMap::new(),
            npc_legacy: BTreeMap::new(),
            predecessors: BTreeMap::new(),
            authored_bindings: None,
            native_recipe_evidence: None,
        })
    }

    /// This catalogue with one more code-built quest's tracks and transitions, every rule and
    /// hash checked again. A key or quest this catalogue already holds is a `DuplicateKey`, so
    /// the hash of every quest already present is unchanged.
    pub fn with_quest(
        &self,
        tracks: Vec<QuestTrack>,
        transitions: Vec<QuestTransition>,
    ) -> Result<Self, QuestCatalogueError> {
        let quests = tracks.iter().map(|track| &track.quest);
        let mut quests = quests.chain(transitions.iter().map(|transition| &transition.quest));
        if let Some(quest) = quests.find(|quest| self.hashes.contains_key(*quest)) {
            return Err(QuestCatalogueError::DuplicateKey(quest.clone()));
        }
        let mut extended = Self::new(
            self.content_revision.clone(),
            self.tracks.values().cloned().chain(tracks).collect(),
            self.transitions
                .values()
                .cloned()
                .chain(transitions)
                .collect(),
        )?;
        // Existing definitions may include the immutable native binding document in their hash.
        extended.hashes.extend(self.hashes.clone());
        extended.completion_sets = self.completion_sets.clone();
        extended.npc_legacy = self.npc_legacy.clone();
        extended.predecessors = self.predecessors.clone();
        extended.authored_bindings = self.authored_bindings.clone();
        extended.native_recipe_evidence = self.native_recipe_evidence.clone();
        Ok(extended)
    }

    /// Admit a fixture-only NPC reward to both the dialogue planner and the locked writer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_fixture_reward_callback(
        &self,
        track: QuestTrack,
        callback: reward_callbacks::RewardCallback,
    ) -> Result<Self, String> {
        reward_callbacks::validate_callbacks(std::slice::from_ref(&callback))?;
        let transition = reward_callbacks::primary_transition(&callback)?;
        let mut catalogue = self
            .with_quest(vec![track], vec![transition])
            .map_err(|error| format!("{error:?}"))?;
        let bindings = catalogue
            .authored_bindings
            .as_mut()
            .ok_or("admitted runtime bindings required for a reward fixture")?;
        let rewards = &mut std::sync::Arc::make_mut(bindings).rewards;
        if rewards.len() >= authored_bindings::MAX_BOUND_STAGES
            || rewards.iter().any(|existing| existing.key == callback.key)
        {
            return Err("reward fixture collision or bound".into());
        }
        rewards.push(callback);
        Ok(catalogue)
    }

    /// Admit a fixture-only world callback to both the dispatcher and the locked writer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_fixture_world_callback(
        &self,
        track: QuestTrack,
        callback: world_callbacks::Callback,
    ) -> Result<Self, String> {
        world_callbacks::validate_callbacks(std::slice::from_ref(&callback))?;
        let transition = world_callbacks::primary_transition(&callback)?;
        let mut catalogue = self
            .with_quest(vec![track], vec![transition])
            .map_err(|error| format!("{error:?}"))?;
        let bindings = catalogue
            .authored_bindings
            .as_mut()
            .ok_or("admitted runtime bindings required for a world fixture")?;
        let world = &mut std::sync::Arc::make_mut(bindings).world;
        if world.iter().any(|existing| existing.key == callback.key) {
            return Err("world fixture collision".into());
        }
        world.push(callback);
        Ok(catalogue)
    }

    /// Test-support fixtures may author an extra transition through the same full
    /// catalogue validation and definition hashing as production content. As with
    /// entities/test-support, this adds no production mutation or fence bypass.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_fixture_transition(
        &self,
        transition: QuestTransition,
    ) -> Result<Self, QuestCatalogueError> {
        let changed_quest = transition.quest.clone();
        let mut transitions: Vec<_> = self.transitions.values().cloned().collect();
        transitions.push(transition);
        let mut updated = Self::new(
            self.content_revision.clone(),
            self.tracks.values().cloned().collect(),
            transitions,
        )?;
        updated.hashes.extend(
            self.hashes
                .iter()
                .filter(|(quest, _)| **quest != changed_quest)
                .map(|(quest, hash)| (quest.clone(), *hash)),
        );
        updated.completion_sets = self.completion_sets.clone();
        updated.npc_legacy.clone_from(&self.npc_legacy);
        updated.predecessors = self.predecessors.clone();
        updated.authored_bindings = self.authored_bindings.clone();
        updated.native_recipe_evidence = self.native_recipe_evidence.clone();
        Ok(updated)
    }

    /// Add a held read-only callback to this composed test catalogue.
    #[cfg(any(test, feature = "test-support"))]
    pub fn add_fixture_read_only_world_callback(
        &mut self,
        callback: world_callbacks::Callback,
    ) -> Result<(), String> {
        let bindings = self
            .authored_bindings
            .as_mut()
            .ok_or("fixture requires a composed quest catalogue")?;
        if !callback.is_read_only() || bindings.world.iter().any(|row| row.key == callback.key) {
            return Err(format!(
                "invalid read-only fixture callback {}",
                callback.key
            ));
        }
        std::sync::Arc::make_mut(bindings).world.push(callback);
        Ok(())
    }

    /// Model a later content activation that declares an exact previous definition compatible.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_fixture_predecessor(
        mut self,
        previous: &Self,
        quest: &str,
    ) -> Result<Self, QuestCatalogueError> {
        let hash = previous
            .definition_hash(quest)
            .ok_or_else(|| QuestCatalogueError::InvalidKey(quest.to_owned()))?;
        self.predecessors
            .entry(quest.to_owned())
            .or_default()
            .push(NpcDefinitionPredecessor {
                hash,
                defaults: previous
                    .tracks
                    .values()
                    .filter(|track| track.quest == quest)
                    .map(|track| (track.key.clone(), track.initial))
                    .collect(),
            });
        Ok(self)
    }

    /// A catalogue with no quest: every transition request is unknown.
    #[must_use]
    pub fn empty(content_revision: impl Into<String>) -> Option<Self> {
        Self::new(content_revision, Vec::new(), Vec::new()).ok()
    }

    #[must_use]
    pub fn authored_world_callbacks(&self) -> Option<&[world_callbacks::Callback]> {
        self.authored_bindings
            .as_ref()
            .map(|runtime| runtime.world.as_slice())
    }

    pub fn authored_bindings(&self) -> Option<&authored_bindings::Bindings> {
        self.authored_bindings
            .as_ref()
            .map(|runtime| &runtime.source)
    }

    pub fn content_revision(&self) -> &str {
        &self.content_revision
    }

    #[must_use]
    pub fn track(&self, key: &str) -> Option<&QuestTrack> {
        self.tracks.get(key)
    }

    /// Immutable declarations used by the admission read view; no progress is written.
    pub fn declared_tracks(&self) -> impl Iterator<Item = &QuestTrack> {
        self.tracks.values()
    }

    #[must_use]
    pub fn transition(&self, key: &str) -> Option<&QuestTransition> {
        self.transitions.get(key)
    }

    /// The optional explicit save restart profile, validated with its dependent
    /// transitions. Its receipt must precede current-save mission progress.
    #[must_use]
    pub fn save_event_restart(&self, quest: &str) -> Option<&QuestTransition> {
        self.transitions
            .get(&shared_world_progress::save_event_restart_key(quest))
    }

    /// The published hash over the quest's tracks and transitions (§6).
    /// Exact citation-only refreshes retain their published save identity.
    #[must_use]
    pub fn definition_hash(&self, quest: &str) -> Option<[u8; 32]> {
        self.hashes
            .get(quest)
            .map(|&current| published_quest_pins::published_hash(quest, current))
    }

    /// Validate `transition` against the stored values (`stored` lacks a track that has no
    /// row, which then reads as its initial value) at database time `now` (Unix seconds). On
    /// success, one change per effect in effect order. Order of refusal: `NOT_SUPPORTED`, then
    /// `STAGE_MISMATCH`, then `OUT_OF_RANGE`; every `from` reads the value before any effect.
    pub fn evaluate(
        &self,
        transition: &QuestTransition,
        stored: &BTreeMap<String, i64>,
        now: i64,
    ) -> Result<Vec<QuestTrackChange>, QuestRefusal> {
        self.evaluate_with_roll(transition, stored, now, None)
    }

    /// Only the fenced writer supplies a fresh database roll after receipt lookup.
    pub fn evaluate_with_roll(
        &self,
        transition: &QuestTransition,
        stored: &BTreeMap<String, i64>,
        now: i64,
        roll: Option<u8>,
    ) -> Result<Vec<QuestTrackChange>, QuestRefusal> {
        if transition.effects.iter().enumerate().any(|(index,effect)| {
            effect.effect==QuestEffectKind::Computed || matches!(effect.effect,
                QuestEffectKind::SetWhenAtLeast {other_effect,..}
                    if usize::from(other_effect)==index || usize::from(other_effect)>=transition.effects.len())
        })
        {
            return Err(QuestRefusal::NotSupported);
        }
        if reward_callbacks::spike_commission_wait(&transition.key, stored, now).is_some() {
            return Err(QuestRefusal::StageMismatch);
        }
        if let Some(nightmare) = world_callbacks::tower_nightmare_rank(&transition.key) {
            let qualifies = [world_callbacks::TOWER_BROTHERHOOD_RANK, nightmare]
                .into_iter()
                .any(|rank| stored.get(rank).is_some_and(|value| *value >= 4));
            if !qualifies {
                return Err(QuestRefusal::StageMismatch);
            }
        }
        let mut current = Vec::with_capacity(transition.effects.len());
        for effect in &transition.effects {
            let track = self
                .tracks
                .get(&effect.track)
                .ok_or(QuestRefusal::NotSupported)?;
            let value = stored
                .get(&effect.track)
                .copied()
                .or_else(|| venore_predecessor::inherited_value(&effect.track, stored))
                .unwrap_or(track.initial);
            if !matches!(effect.effect, QuestEffectKind::AdvanceRewardClock { .. })
                && !effect
                    .from
                    .holds(spike_visits::observed(&effect.track, value), now)
            {
                if effect.track
                    == "oteryn:quest-progress/quest/u8_54/the_new_frontier/last_tome_delivery"
                    && matches!(effect.from, QuestComparison::ElapsedAtLeast(_))
                {
                    return Err(QuestRefusal::TomeDeliveryCooldown);
                }
                return Err(QuestRefusal::StageMismatch);
            }
            current.push((track, value));
        }
        let native = transition
            .effects
            .iter()
            .find_map(|effect| match effect.effect {
                QuestEffectKind::Native(rule) => Some(rule),
                _ => None,
            });
        let native_after = if let Some(rule) = native {
            if !rule.valid_effects(&transition.quest, &transition.effects) {
                return Err(QuestRefusal::NotSupported);
            }
            let snapshot = current
                .iter()
                .map(|(track, value)| (track.key.clone(), *value))
                .collect();
            Some(rule.evaluate_at(&snapshot, now, roll)?)
        } else {
            None
        };
        transition
            .effects
            .iter()
            .zip(current.iter().copied())
            .map(|(effect, (track, before))| {
                let after = match effect.effect {
                    QuestEffectKind::RaiseTo(value)
                    | QuestEffectKind::RaiseToWithBinding { value, .. } => Some(before.max(value)),
                    QuestEffectKind::Set(value) | QuestEffectKind::SetWithBinding { value, .. } => {
                        Some(spike_visits::record(&effect.track, value))
                    }
                    QuestEffectKind::Add(delta) | QuestEffectKind::AddWithBinding { delta, .. } => {
                        before.checked_add(delta)
                    }
                    QuestEffectKind::AddAtLeast { delta, minimum } => {
                        before.checked_add(delta).map(|value| value.max(minimum))
                    }
                    QuestEffectKind::HuntMissionProgress {
                        kill_counter,
                        maximum,
                    } => {
                        // The locked counter also carries kills earned before journal mirroring.
                        current.get(usize::from(kill_counter)).map(|(_, kills)| {
                            (kills.saturating_add(2))
                                .max(before.saturating_add(1))
                                .min(i64::from(maximum))
                        })
                    }
                    QuestEffectKind::SetNow | QuestEffectKind::SetNowWithBinding { .. } => {
                        Some(now)
                    }
                    QuestEffectKind::AdvanceRewardClock { .. } => {
                        Some(if before < 0 || effect.from.holds(before, now) {
                            now
                        } else {
                            before
                        })
                    }
                    QuestEffectKind::SetIf { equals, value } => {
                        Some(if before == equals { value } else { before })
                    }
                    QuestEffectKind::Computed => None,
                    QuestEffectKind::SetWhenAtLeast {
                        other_effect,
                        minimum,
                        value,
                    } => current
                        .get(usize::from(other_effect))
                        .map(|(_, observed)| if *observed >= minimum { value } else { before }),
                    QuestEffectKind::Native(_) => native_after
                        .as_ref()
                        .and_then(|after| after.get(&effect.track).copied()),
                }
                .filter(|after| (track.min..=track.max).contains(after))
                .ok_or(QuestRefusal::OutOfRange)?;
                Ok(QuestTrackChange {
                    track: effect.track.clone(),
                    before,
                    after,
                })
            })
            .collect()
    }
}

/// A content revision spelling, as the Character interpretation revisions (`0005`).
fn valid_revision(value: &str) -> bool {
    let mut bytes = value.bytes();
    value.len() <= 128
        && bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
}

fn push_text(out: &mut Vec<u8>, text: &str) {
    // Keys are at most 128 bytes (RL-06), so a u16 length frames them exactly.
    out.extend_from_slice(&u16::try_from(text.len()).unwrap_or(u16::MAX).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// SHA-256 over the quest key, its tracks and its transitions in key order, each with its
/// `experience` reward (§6; version 2): never journal text, so only text edits never block players
/// in progress.
fn definition_hash(
    quest: &str,
    tracks: &BTreeMap<String, QuestTrack>,
    transitions: &BTreeMap<String, QuestTransition>,
) -> [u8; 32] {
    let mut out = b"oteryn:quest-definition\0".to_vec();
    out.push(DEFINITION_HASH_VERSION);
    push_text(&mut out, quest);
    let owned: Vec<&QuestTrack> = tracks.values().filter(|t| t.quest == quest).collect();
    out.extend_from_slice(&u32::try_from(owned.len()).unwrap_or(u32::MAX).to_be_bytes());
    for track in owned {
        push_text(&mut out, &track.key);
        for value in [track.initial, track.min, track.max] {
            out.extend_from_slice(&value.to_be_bytes());
        }
    }
    let owned: Vec<&QuestTransition> = transitions
        .values()
        .filter(|transition| {
            transition.quest == quest
                // Receipt-only rituals have no effect on existing journal state.
                && !(transition.effects.is_empty()
                    && world_callbacks::shared_ritual::registered_transition(transition))
                // Offering receipts change custody and Channel state, without a quest-state write.
                && !world_callbacks::shared_offerings::registered_transition(transition)
        })
        .collect();
    out.extend_from_slice(&u32::try_from(owned.len()).unwrap_or(u32::MAX).to_be_bytes());
    for transition in owned {
        push_text(&mut out, &transition.key);
        out.push(u8::from(transition.completes));
        out.push(u8::try_from(transition.effects.len()).unwrap_or(u8::MAX));
        for effect in &transition.effects {
            push_text(&mut out, &effect.track);
            effect.from.encode(&mut out);
            effect.effect.encode(&mut out);
        }
        match transition.experience {
            None => out.push(0),
            Some(experience) => {
                out.push(1);
                out.extend_from_slice(&experience.to_be_bytes());
            }
        }
    }
    for transition in transitions
        .values()
        .filter(|transition| transition.quest == quest && transition.world_change.is_some())
    {
        out.extend_from_slice(b"world-change-gate/v1");
        push_text(&mut out, &transition.key);
        if let Some(change) = &transition.world_change {
            push_text(&mut out, change);
        }
    }
    Sha256::digest(&out).into()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const QUEST: &str = "oteryn:quest/test.rats";
    const STAGE: &str = "oteryn:quest-progress/test.rats.stage";
    const TIMER: &str = "oteryn:quest-progress/test.rats.timer";

    fn track(key: &str, initial: i64, min: i64, max: i64) -> QuestTrack {
        QuestTrack {
            key: key.into(),
            quest: QUEST.into(),
            initial,
            min,
            max,
        }
    }

    fn effect(track: &str, from: QuestComparison, effect: QuestEffectKind) -> QuestEffect {
        QuestEffect {
            track: track.into(),
            from,
            effect,
        }
    }

    fn transition(key: &str, effects: Vec<QuestEffect>, completes: bool) -> QuestTransition {
        QuestTransition {
            world_change: None,
            key: key.into(),
            quest: QUEST.into(),
            effects,
            completes,
            experience: None,
        }
    }

    fn catalogue(transitions: Vec<QuestTransition>) -> QuestStateCatalogue {
        QuestStateCatalogue::new(
            "content-1",
            vec![track(STAGE, -1, -1, 10), track(TIMER, 0, 0, i64::MAX)],
            transitions,
        )
        .expect("catalogue")
    }

    fn run(
        catalogue: &QuestStateCatalogue,
        key: &str,
        stored: &[(&str, i64)],
        now: i64,
    ) -> Result<Vec<QuestTrackChange>, QuestRefusal> {
        let stored = stored
            .iter()
            .map(|(key, value)| ((*key).to_owned(), *value))
            .collect();
        let transition = catalogue.transition(key).expect("transition");
        catalogue.evaluate(transition, &stored, now)
    }

    #[test]
    fn conditional_set_matches_exact_value_preserves_other_values_and_binds_hash() {
        const KEY: &str = "oteryn:quest-transition/test.conditional-reset";
        let make = |equals| {
            catalogue(vec![transition(
                KEY,
                vec![effect(
                    STAGE,
                    QuestComparison::Any,
                    QuestEffectKind::SetIf { equals, value: 0 },
                )],
                false,
            )])
        };
        let catalogue = make(1);
        for before in [-1, 0, 1, 2] {
            let changes =
                run(&catalogue, KEY, &[(STAGE, before)], 100).expect("conditional effect");
            assert_eq!(
                changes,
                vec![QuestTrackChange {
                    track: STAGE.into(),
                    before,
                    after: if before == 1 { 0 } else { before },
                }]
            );
        }
        assert_ne!(
            catalogue.definition_hash(QUEST),
            make(2).definition_hash(QUEST)
        );
        for kind in [
            QuestEffectKind::SetIf {
                equals: 11,
                value: 0,
            },
            QuestEffectKind::SetIf {
                equals: 1,
                value: 11,
            },
        ] {
            assert!(
                QuestStateCatalogue::new(
                    "content-1",
                    vec![track(STAGE, -1, -1, 10)],
                    vec![transition(
                        KEY,
                        vec![effect(STAGE, QuestComparison::Any, kind)],
                        false
                    )]
                )
                .is_err()
            );
        }
    }

    #[test]
    fn keys_are_oteryn_keys_within_rl_06() {
        assert!(valid_quest_key(STAGE));
        assert!(valid_quest_key(&format!("oteryn:{}", "a".repeat(121))));
        for key in [
            "oteryn:".to_owned(),
            "canary:quest-progress/1".to_owned(),
            "oteryn:bad key".to_owned(),
            format!("oteryn:{}", "a".repeat(122)),
        ] {
            assert!(!valid_quest_key(&key), "{key}");
        }
    }

    #[test]
    fn the_catalogue_refuses_foreign_unknown_duplicate_and_oversized_effects() {
        use QuestCatalogueError as E;
        let set = |track: &str| effect(track, QuestComparison::Any, QuestEffectKind::Set(1));
        let other = QuestTrack {
            quest: "oteryn:quest/test.other".into(),
            ..track("oteryn:quest-progress/other", 0, 0, 1)
        };
        let build = |transition: QuestTransition| {
            QuestStateCatalogue::new(
                "content-1",
                vec![track(STAGE, 0, -1, 10), other.clone()],
                vec![transition],
            )
        };
        assert!(matches!(
            build(transition(
                "oteryn:t/1",
                vec![set("oteryn:quest-progress/other")],
                false
            )),
            Err(E::ForeignTrack(_))
        ));
        assert!(matches!(
            build(transition(
                "oteryn:t/1",
                vec![set("oteryn:quest-progress/none")],
                false
            )),
            Err(E::UnknownTrack(_))
        ));
        assert!(matches!(
            build(transition(
                "oteryn:t/1",
                vec![set(STAGE), set(STAGE)],
                false
            )),
            Err(E::DuplicateEffectTrack(_))
        ));
        assert!(matches!(
            build(transition(
                "oteryn:t/1",
                vec![set(STAGE); QUESTSTATE0_RL_02 + 1],
                false
            )),
            Err(E::TooManyEffects(_))
        ));
        assert!(matches!(
            build(transition(
                "oteryn:t/1",
                vec![effect(
                    STAGE,
                    QuestComparison::Any,
                    QuestEffectKind::Set(11)
                )],
                false
            )),
            Err(E::InvalidEffect(_))
        ));
        assert!(matches!(
            build(transition("oteryn:t/1", vec![], false)),
            Err(E::InvalidEffect(_))
        ));
        assert!(matches!(
            QuestStateCatalogue::new("content-1", vec![track(STAGE, 11, -1, 10)], vec![]),
            Err(E::InvalidBounds(_))
        ));
        assert!(build(transition("oteryn:t/1", vec![], true)).is_ok());
        // QUESTGATE0-RL-05: experience is 1 to 100,000,000; anything else is not admitted.
        let rewarded = |experience| QuestTransition {
            world_change: None,
            experience: Some(experience),
            ..transition("oteryn:t/1", vec![set(STAGE)], false)
        };
        for experience in [1, QUESTGATE0_RL_05] {
            assert!(build(rewarded(experience)).is_ok(), "{experience}");
        }
        for experience in [0, -1, QUESTGATE0_RL_05 + 1, i64::MIN, i64::MAX] {
            assert!(
                matches!(build(rewarded(experience)), Err(E::InvalidExperience(_))),
                "{experience}"
            );
        }
    }

    #[test]
    fn every_comparison_and_effect_kind() {
        let catalogue = catalogue(vec![
            transition(
                "oteryn:t/start",
                vec![
                    effect(STAGE, QuestComparison::Eq(-1), QuestEffectKind::Set(1)),
                    effect(TIMER, QuestComparison::Any, QuestEffectKind::SetNow),
                ],
                false,
            ),
            transition(
                "oteryn:t/step",
                vec![
                    effect(
                        STAGE,
                        QuestComparison::Between(1, 3),
                        QuestEffectKind::Add(2),
                    ),
                    effect(
                        TIMER,
                        QuestComparison::ElapsedAtLeast(60),
                        QuestEffectKind::SetNow,
                    ),
                ],
                true,
            ),
        ]);
        let start = run(&catalogue, "oteryn:t/start", &[], 1_000).expect("start");
        assert_eq!(
            start,
            vec![
                QuestTrackChange {
                    track: STAGE.into(),
                    before: -1,
                    after: 1
                },
                QuestTrackChange {
                    track: TIMER.into(),
                    before: 0,
                    after: 1_000
                },
            ]
        );
        assert_eq!(
            run(&catalogue, "oteryn:t/start", &[(STAGE, 1)], 1_000),
            Err(QuestRefusal::StageMismatch)
        );
        let stored = [(STAGE, 1), (TIMER, 1_000)];
        assert_eq!(
            run(&catalogue, "oteryn:t/step", &stored, 1_059),
            Err(QuestRefusal::StageMismatch),
            "59 seconds have not elapsed"
        );
        assert_eq!(
            run(&catalogue, "oteryn:t/step", &stored, 1_060).expect("elapsed")[0].after,
            3
        );
        assert_eq!(
            run(
                &catalogue,
                "oteryn:t/step",
                &[(STAGE, 9), (TIMER, 0)],
                1_060
            ),
            Err(QuestRefusal::StageMismatch)
        );
        for (comparison, value, holds) in [
            (QuestComparison::Ne(1), 1, false),
            (QuestComparison::Ne(1), 2, true),
            (QuestComparison::Lt(1), 0, true),
            (QuestComparison::Lt(1), 1, false),
            (QuestComparison::Le(1), 1, true),
            (QuestComparison::Gt(1), 1, false),
            (QuestComparison::Gt(1), 2, true),
            (QuestComparison::Ge(1), 1, true),
            (QuestComparison::Ge(1), 0, false),
            (QuestComparison::ElapsedAtLeast(0), i64::MIN, true),
            (QuestComparison::ElapsedAtLeast(i64::MAX), i64::MIN, true),
        ] {
            assert_eq!(comparison.holds(value, 0), holds, "{comparison:?} {value}");
        }
    }

    #[test]
    fn results_stay_in_bounds_and_add_is_checked() {
        let catalogue = catalogue(vec![
            transition(
                "oteryn:t/add",
                vec![effect(STAGE, QuestComparison::Any, QuestEffectKind::Add(5))],
                false,
            ),
            transition(
                "oteryn:t/overflow",
                vec![effect(TIMER, QuestComparison::Any, QuestEffectKind::Add(1))],
                false,
            ),
            transition(
                "oteryn:t/computed",
                vec![
                    effect(STAGE, QuestComparison::Eq(7), QuestEffectKind::Set(1)),
                    effect(TIMER, QuestComparison::Any, QuestEffectKind::Computed),
                ],
                false,
            ),
            transition(
                "oteryn:t/now",
                vec![effect(STAGE, QuestComparison::Any, QuestEffectKind::SetNow)],
                false,
            ),
        ]);
        assert_eq!(
            run(&catalogue, "oteryn:t/add", &[(STAGE, 5)], 0).expect("at max")[0].after,
            10
        );
        assert_eq!(
            run(&catalogue, "oteryn:t/add", &[(STAGE, 6)], 0),
            Err(QuestRefusal::OutOfRange)
        );
        assert_eq!(
            run(&catalogue, "oteryn:t/overflow", &[(TIMER, i64::MAX)], 0),
            Err(QuestRefusal::OutOfRange)
        );
        assert_eq!(
            run(&catalogue, "oteryn:t/computed", &[], 0),
            Err(QuestRefusal::NotSupported),
            "NOT_SUPPORTED comes before the stage check"
        );
        assert_eq!(
            run(&catalogue, "oteryn:t/now", &[], 1_522_018_605),
            Err(QuestRefusal::OutOfRange)
        );
    }

    #[test]
    fn the_definition_hash_covers_tracks_and_transitions_of_its_quest_only() {
        let base = catalogue(vec![transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(1),
            )],
            false,
        )]);
        let hash = base.definition_hash(QUEST).expect("hash");
        assert_eq!(
            catalogue(vec![transition(
                "oteryn:t/start",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(-1),
                    QuestEffectKind::Set(1)
                )],
                false,
            )])
            .definition_hash(QUEST),
            Some(hash),
            "deterministic"
        );
        for changed in [
            transition(
                "oteryn:t/start",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(0),
                    QuestEffectKind::Set(1),
                )],
                false,
            ),
            transition(
                "oteryn:t/start",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(-1),
                    QuestEffectKind::Set(2),
                )],
                false,
            ),
            transition(
                "oteryn:t/start",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(-1),
                    QuestEffectKind::Set(1),
                )],
                true,
            ),
            transition(
                "oteryn:t/begin",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(-1),
                    QuestEffectKind::Set(1),
                )],
                false,
            ),
        ] {
            assert_ne!(catalogue(vec![changed]).definition_hash(QUEST), Some(hash));
        }
        let bounds = QuestStateCatalogue::new(
            "content-1",
            vec![track(STAGE, -1, -1, 11), track(TIMER, 0, 0, i64::MAX)],
            vec![],
        )
        .expect("catalogue");
        assert_ne!(bounds.definition_hash(QUEST), Some(hash));
        // Another quest and another content revision leave this quest's hash unchanged.
        let other = QuestStateCatalogue::new(
            "content-2",
            vec![
                track(STAGE, -1, -1, 10),
                track(TIMER, 0, 0, i64::MAX),
                QuestTrack {
                    quest: "oteryn:quest/test.other".into(),
                    ..track("oteryn:quest-progress/other", 0, 0, 1)
                },
            ],
            vec![transition(
                "oteryn:t/start",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(-1),
                    QuestEffectKind::Set(1),
                )],
                false,
            )],
        )
        .expect("catalogue");
        assert_eq!(other.definition_hash(QUEST), Some(hash));
        assert_eq!(other.content_revision(), "content-2");
        // A reward is part of the transition (§6; QUEST-GATE-0 §5.5): adding or changing one
        // changes the hash, so an in-progress Character is refused, never awarded the new amount.
        let rewarded = catalogue(vec![QuestTransition {
            world_change: None,
            experience: Some(500),
            ..transition(
                "oteryn:t/start",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(-1),
                    QuestEffectKind::Set(1),
                )],
                false,
            )
        }]);
        let rewarded_hash = rewarded.definition_hash(QUEST).expect("hash");
        assert_ne!(rewarded_hash, hash);
        let rewarded_more = catalogue(vec![QuestTransition {
            world_change: None,
            experience: Some(501),
            ..transition(
                "oteryn:t/start",
                vec![effect(
                    STAGE,
                    QuestComparison::Eq(-1),
                    QuestEffectKind::Set(1),
                )],
                false,
            )
        }]);
        assert_ne!(rewarded_more.definition_hash(QUEST), Some(rewarded_hash));
        assert_ne!(rewarded_more.definition_hash(QUEST), Some(hash));
        assert_eq!(
            rewarded
                .transition("oteryn:t/start")
                .and_then(|transition| transition.experience),
            Some(500)
        );
        assert_eq!(QuestRefusal::RevisionMismatch.code(), "REVISION_MISMATCH");
        assert!(QuestStateCatalogue::empty("content-1").is_some());
        assert!(QuestStateCatalogue::empty("bad revision").is_none());
    }
    #[test]
    fn fixture_transition_keeps_full_owner_and_duplicate_validation() -> Result<(), String> {
        let base = catalogue(vec![]);
        let aging = transition(
            "oteryn:quest-transition/test.rats.fixture-age",
            vec![effect(
                TIMER,
                QuestComparison::Any,
                QuestEffectKind::Add(-1801),
            )],
            false,
        );
        let extended = base
            .with_fixture_transition(aging.clone())
            .map_err(|error| format!("{error:?}"))?;
        assert_ne!(extended.definition_hash(QUEST), base.definition_hash(QUEST));
        assert!(matches!(
            extended.with_fixture_transition(aging),
            Err(QuestCatalogueError::DuplicateKey(_))
        ));
        let foreign = QuestTransition {
            world_change: None,
            key: "oteryn:quest-transition/test.rats.foreign".into(),
            quest: "oteryn:quest.other".into(),
            effects: vec![effect(
                TIMER,
                QuestComparison::Any,
                QuestEffectKind::Add(-1801),
            )],
            completes: false,
            experience: None,
        };
        assert!(matches!(
            base.with_fixture_transition(foreign),
            Err(QuestCatalogueError::ForeignTrack(_))
        ));
        Ok(())
    }

    #[test]
    fn held_counterspell_callback_resolves_only_in_fixture_catalogue() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let base = loaded.catalogue();
        let callback = world_callbacks::parse(include_str!(
            "../../../../../content/quests/world-callbacks-held/counterspell-step-ins.json"
        ))?
        .into_iter()
        .find(|callback| {
            callback
                .key
                .ends_with("shattered-isles-energy-barrier-32576")
        })
        .ok_or("held Counterspell barrier")?;
        let mut fixture = base.clone();
        fixture.add_fixture_read_only_world_callback(callback.clone())?;
        assert!(world_callbacks::load_for(&fixture)?.contains(&callback));
        assert!(
            world_callbacks::load_for(base)?
                .iter()
                .all(|row| row.key != callback.key)
        );
        Ok(())
    }
}
