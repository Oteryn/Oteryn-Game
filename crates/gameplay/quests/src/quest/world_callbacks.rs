//! QUESTCB2: bounded, declarative world callbacks. Coordinates use native negative floors.
pub use super::native_rules::NativeRule;
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

#[cfg(test)]
mod gnomebase_portal_tests;
#[cfg(test)]
mod m39_sample_tests;
pub(super) mod published_markers;
mod selector_partitions;
pub mod spike_mound;
#[cfg(test)]
mod vengoth_tests;
mod vocation_step;

mod wave;
mod witness;
pub use wave::{Cries, Lure, Wave};

crate::quest::native_facts::objects::facts!("world-callbacks.json",
    braindeath_coffin: &'static str => text,
    skinning_knife: &'static str => text,
    realm_trial: &'static str => text,
    realm_quest: &'static str => text,
    ordinary_coffin: &'static str => text,
    ordinary_side: &'static str => text,
    weakened_coffin: &'static str => text,
    weakened_side: &'static str => text,
    coffin_questline: &'static str => text,
    realm_action: u16 => u16,
    skinning_count: u16 => u16,
    horn_targets: [&'static str; 2] => texts,
    battle_passages: [&'static str; 2] => texts,
    children_quest: &'static str => text,
    teleport_access: &'static str => text,
    access_bounds: [i64; 3] => stages,
    library_quest: &'static str => text,
    library_prefix: &'static str => text,
    hive: &'static str => text,
    tinder_entries: [&'static str; 3] => texts,
    tinder_event: &'static str => text,
    creep_exits: [&'static str; 2] => texts,
    creep_prefix: &'static str => text,
    creep_event: &'static str => text,
    serpent_entries: [&'static str; 3] => texts,
    serpent_event: &'static str => text,
    serpent_stage: u8 => u8,
    grimvale_entry: &'static str => text,
    grimvale_event: &'static str => text,
    roshamuul_entry: &'static str => text,
    roshamuul_event: &'static str => text,
    tower_entry: &'static str => text,
    tower_event: &'static str => text,
    poacher_entry: &'static str => text,
    poacher_event: &'static str => text,
    traverse_stage: u8 => u8,
    upper_entries: [&'static str; 2] => texts,
    upper_stage: u8 => u8,
    observe_game: &'static str => text,
    observe_stage: u8 => u8,
    deepling_bosses: [&'static str; 6] => texts,
    deepling_event: &'static str => text,
    deepling_stage: u8 => u8,
    mortar: &'static str => text,
    mortar_stage: u8 => u8,
    resonance: &'static str => text,
    resonance_stage: u8 => u8,
    mammoth: &'static str => text,
    vengoth_entries: [&'static str; 2] => texts,
    vengoth_positions: [Position; 2] => positions,
    vengoth_appearances: [u16; 2] => ids,
    vengoth_lines: [u16; 2] => ids,
    feaster_quest: &'static str => text,
    vengoth_destination: Position => position,
    vengoth_level: u32 => u32,
    depths_quest: &'static str => text,
    depths_prefix: &'static str => text,
    cartography_quest: &'static str => text,
    cartography_prefix: &'static str => text,
    survey_tool: &'static str => text,
    mound_prefix: &'static str => text,
    charts: [&'static str; 2] => texts,
    feaster_entries: [&'static str; 2] => texts,
    empty_tools: [&'static str; 2] => texts,
    forest_gates: [&'static str; 2] => texts,
    monk_items: [u64; 7] => numbers,
    monk_spells: [&'static str; 3] => texts,
    m01b_prefix: &'static str => text,
    anniversary_prefix: &'static str => text,
    anniversary_return: &'static str => text,
    time_machine_prefix: &'static str => text,
    pits_entry: &'static str => text,
    journal_prefix: &'static str => text,
    bewitched_quest: &'static str => text,
    bewitched_contribution: &'static str => text,
    pits_quest: &'static str => text,
    pits_prefix: &'static str => text,
    pits_added_tracks: [&'static str; 3] => texts,
    tinder_quest: &'static str => text,
    tinder_cooldown: &'static str => text,
    tinder_obedience: &'static str => text,
    summit_maximum: i64 => i64,
    tinder_prefix: &'static str => text,
    brotherhood_rank: &'static str => text,
    lower_tower_rank: i64 => i64,
    lower_tower_cells: [&'static str; 3] => texts,
    middle_tower_rank: i64 => i64,
    middle_tower_cells: [&'static str; 3] => texts,
    tower_cells: [&'static str; 3] => texts,
    nightmare_rank: &'static str => text,
);

pub(super) const INQUISITION_WARDS: &str =
    include_str!("../../../../../content/quests/world-callbacks/inquisition-wards.json");

pub const EMBEDDED: &str = include_str!("../../../../../content/quests/world-callbacks.json");
// Each source document retains its closed admission bound.
pub const MAX_CALLBACKS: usize = 512;
/// Completes the authored Braindeath quest at the coffin whose bag the Beregar chest owns.
pub const BRAINDEATH_COFFIN: &str = FACTS.braindeath_coffin;
// The published world, native, and restored Twenty Miles cohorts share a boot bound.
// Standalone source documents retain the 512-callback bound above.
// Ten documents' worth: the authored quest rows outgrew the eight-document bound.
pub(crate) const MAX_RUNTIME_CALLBACKS: usize = 10 * MAX_CALLBACKS;
const MAX_COFFIN_RECOVERY_VARIANTS: usize = 2;
pub(super) const MAX_EMBEDDED_CALLBACKS: usize =
    MAX_RUNTIME_CALLBACKS + MAX_COFFIN_RECOVERY_VARIANTS + spike_mound::MAX_PUBLISHED;
pub const MAX_EFFECTS: usize = 8;
/// The last magic effect of Crystal's `MagicEffectClasses` (`CONST_ME_FIST_ATTACK`).
pub(super) const MAX_MAGIC_EFFECT: u16 = 309;
/// So many rows may share one selector, each for a part of what a player can bring to it.
const MAX_SELECTOR_PEERS: usize = 16;
pub const MAX_SELECTOR_POSITIONS: usize = 8;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub x: u16,
    pub y: u16,
    pub floor: i8,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Use,
    StepIn,
    StepOut,
    AddItem,
    RemoveItem,
}

#[cfg(test)]
mod admission_tests;
mod ambush;
pub use ambush::Ambush;
mod arbaziloth;
mod asura_authored;
#[cfg(test)]
mod botany_tests;
mod character_requirements;
pub use character_requirements::{
    ActiveCondition, CharacterRequirements, OutfitAddonRequirement, marapur_dive,
};
mod clear_area;
pub use clear_area::ClearArea;
mod clock;
mod completed_quests;
mod condition;
pub use condition::{ConditionEffect, QuestCondition, QuestConditionKind, SpeedFormula};
mod corpse_transform;
mod counter_initials;
#[cfg(test)]
mod counter_initials_tests;
pub(super) mod counter_journal;
pub use corpse_transform::{CorpseOutcome, CorpseOutcomeEffect, CorpseTransform};
mod counterparts;
pub mod court_warlock;
pub mod cradle;
mod craft_epoch;
mod creature_removal;
pub use creature_removal::CreatureRemoval;
mod dense_ground;
mod dense_step_teleport;
mod destroy_tools;
mod effects;
pub mod elemental_gate;
mod endurance;
pub use endurance::{BEAT_SECONDS, Endurance, EnduranceArea, EnduranceMessage};
#[cfg(test)]
mod endurance_tests;
pub mod escort;
pub mod event_minigames;
mod feaster_routes;
pub mod ground;
pub mod ground_add;
mod ground_stack;
mod guarded_routes;
mod harm;
pub(super) use harm::separate_bands;
pub use harm::{ChanceBand, Harm, HarmElement, LifeShare, PlayerVitals};
#[cfg(test)]
mod harm_tests;
#[cfg(test)]
mod ice_islands_tests;
mod imported_explore;
mod legacy_world_claims;
pub mod light_period;
pub use legacy_world_claims::{
    OUTFOX_CACHE, SERPENTINE_PEARL_CLAIM, legacy_world_claim, legacy_world_source_unique,
};
mod live_admission;
mod native_trials;
#[cfg(test)]
mod owner_tests;
#[cfg(test)]
mod paid_step_tests;
mod per_use_reward;
pub mod personal_trial;
pub mod phase;
mod puzzle;
pub use puzzle::{
    BlastRoom, EjectPlayers, FUSE_ITEMS, FuseItem, Gathering, GatheringStation, MAX_SWAP_ITEMS,
    MAX_SWAP_TILES, StagedDeath, SwapTile, TimedSwap,
};
#[cfg(test)]
mod puzzle_tests;
#[cfg(test)]
mod quarry_survey_tests;
mod questpc7_compat;
mod random_outcome;

pub use random_outcome::RandomOutcome;
mod remove_item;
pub use remove_item::remove_item_transform;
#[cfg(test)]
mod scripted_teleport_tests;
mod seasonal;
#[cfg(test)]
mod selected_tool_tests;
pub mod shared_offerings;
pub(super) mod shared_ritual;
pub use shared_ritual::{RitualWave, SharedRitual};
mod shared_trial;
pub use shared_trial::{SharedTrial, Trial, TrialWave};
#[cfg(test)]
mod solid_repair_tests;
mod solid_repairs;
pub mod stag_surface;
mod state_operations;
pub mod survey;
mod target_range;
pub mod timira_chest;
pub mod timira_group;
pub mod timira_water;
pub mod tool_outcomes;
pub use target_range::{TARGETS, TargetHit, TargetRange};
#[cfg(test)]
mod target_range_tests;
mod treasure_source;
#[cfg(test)]
mod treasure_source_tests;
pub use effects::{
    ActorRelativeSpawn, AnnualWindow, CallbackEffectSet, CallbackEffects, CarriedTargetTransform,
    ClearedEncounterWave, CracklerVortex, Encounter, EncounterCreatureMorph, EncounterDeployment,
    EncounterGroupLease, EncounterMonster, EncounterPhase, EncounterPlayer, EncounterRecovery,
    EncounterSequence, EncounterSex, EncounterTiming, EncounterWave, EncounterWaveSequence, Facing,
    GraveDanger, GraveFight, ItemCycle, ItemDisguiseRequirement, ItemPresence, MagicEffect,
    MountReward, PairedTransform, PartyStation, PartyTransfer, Portal, PortalPair, QuestCompletion,
    RebirthPhase, RewardDoor, SharedLatch, Skirmish, StartupTransform, StepInTransition,
    TBI_TECHNOMANCER_LEVER, TargetDecay, TargetTransform, TimedEncounterWave, TimedInteraction,
    TimedItemPlacement, TimedMechanic, TimedObstruction, TransientSpawn, WardWaves,
};
pub use ground_stack::{
    GroundStackEntry, GroundStackFact, ground_stack_matches, ground_stack_matches_at,
};
pub use reward_draw::{RewardDraw, RewardOutcome};

mod scene;
pub use scene::{
    GroundScene, GroundSceneGroup, SceneEdit, SceneEdits, SceneEvacuation, SceneRelocation,
    SceneRelocationOccupants,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NativeSelector {
    pub position: Position,
    pub ordinal: u8,
    pub appearance: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    /// Native use-with target, matched against its current Ground Item definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_definition: Option<String>,
    pub position: Option<Position>,
    /// Alternate step tiles share one canonical callback/activation identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub position_aliases: Vec<Position>,
    /// Exact native top-level stack ordinal; never a fabricated source UID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordinal: Option<u16>,
    pub unique: Option<u16>,
    pub action: Option<u16>,
    pub appearance: Option<u16>,
    /// Exact plain-base counterpart; legacy selectors remain an alternative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<NativeSelector>,
}

impl Selector {
    #[must_use]
    pub fn matches_position(&self, position: Position) -> bool {
        if self.position_aliases.len() >= MAX_SELECTOR_POSITIONS {
            return false;
        }
        match self.position {
            Some(primary) => primary == position || self.position_aliases.contains(&position),
            None => self.position_aliases.is_empty(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Passage {
    pub position: Position,
    pub appearance: u16,
    /// Literal source lookup: skip an absent object, never an ambiguous one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub if_present: bool,
    #[serde(default)]
    pub replacement: Option<u16>,
    /// Explicit solid projection, admitted only for exact native consuming repairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement_passable: Option<bool>,
    /// Source-asymmetric lever: remove `appearance`, then create this different wall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_on_close: Option<u16>,
    /// Toggle only when this removable passage is present for opening, or absent
    /// for closing. Discordant source states leave the whole callback unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub require_state: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Offering {
    pub position: Position,
    pub item: String,
    pub count: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    pub track: String,
    pub minimum: i64,
    pub maximum: i64,
    pub set: i64,
    /// Replace only this exact locked value; other values are retained.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_if: Option<i64>,
    /// Explicit bounded repetition: `set` is the terminal cap, not the per-use value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<i64>,
    /// Preserve the track value within a receipt-bearing quest transition.
    #[serde(default, skip_serializing_if = "is_false")]
    pub preserve: bool,
    /// Add `set` to the locked value instead of replacing it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub increment: bool,
    /// Preserve higher progress while raising lower values to `set`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub at_least: bool,
    /// Validate quest progress without writing tracks, state, receipts or revisions.
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

mod bindings;
pub mod boss_room;
#[cfg(test)]
mod mammoth_tests;
mod native;
mod nomads_land;
mod nomads_window;
use native::valid_native_callback;
pub use nomads_window::alternate_completion_receipt as nomads_window_alternate_receipt;
pub use phase::select_storage_phase;

/// Creature appearance projected only while this committed Quest track is in range.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Disguise {
    pub track: String,
    pub minimum: i64,
    pub maximum: i64,
    pub creature: String,
}

impl Disguise {
    fn valid_for(&self, callback: &Callback) -> bool {
        self.minimum > 0
            && self.maximum >= self.minimum
            && self.maximum <= i64::from(u16::MAX)
            && self
                .creature
                .strip_prefix("oteryn:creature.")
                .is_some_and(|tail| {
                    !tail.is_empty()
                        && tail
                            .bytes()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                })
            && callback.trigger == Trigger::Use
            && callback.selector.position.is_some()
            && !callback.is_read_only()
            && callback.storage.iter().any(|s| {
                s.track == self.track
                    && !s.preserve
                    && !s.read_only
                    && s.maximum < self.minimum
                    && s.set == self.minimum
            })
    }

    pub fn active(&self, tracks: &std::collections::BTreeMap<String, i64>) -> bool {
        tracks
            .get(&self.track)
            .is_some_and(|value| (self.minimum..=self.maximum).contains(value))
    }
}

/// Ambiguous concurrent disguises fail closed; a registry order never chooses authority.
pub fn active_disguise(
    tracks: &std::collections::BTreeMap<String, i64>,
) -> Result<Option<&'static Disguise>, String> {
    static RULES: std::sync::OnceLock<Result<Vec<&Disguise>, String>> = std::sync::OnceLock::new();
    let rules = RULES
        .get_or_init(|| {
            let rules = embedded_callbacks()?
                .iter()
                .filter_map(|callback| callback.disguise.as_ref())
                .collect::<Vec<_>>();
            if rules.len() > 32 {
                return Err("quest disguise bounds".into());
            }
            Ok(rules)
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let mut active = rules.iter().copied().filter(|rule| rule.active(tracks));
    let first = active.next();
    if active.next().is_some() {
        return Err("ambiguous quest disguise".into());
    }
    Ok(first)
}

/// Exact carried material required alongside a World tool's primary input.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CraftIngredient {
    pub item: String,
    pub count: u16,
}

/// Bounded carried inputs applied to the selected World object. The receipt
/// owner locks all materials before consuming any of them.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ItemOnTarget {
    /// Require the locked carried tool's exact fluid subtype. Zero denotes an empty vessel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_fluid_subtype: Option<u8>,
    pub item: String,
    /// Exact interchangeable source definitions, never wildcard identity matching.
    #[serde(
        default,
        deserialize_with = "destroy_tools::read",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub alternatives: Vec<String>,
    pub count: u16,
    pub replacement: Option<String>,
    pub target_replacement: Option<u16>,
    /// Remove exactly the selected base object after its fenced collection commits.
    #[serde(default, skip_serializing_if = "is_false")]
    pub target_remove: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reusable: bool,
    /// Explicit automatic debit on a fenced native STEP, without a client tool handle.
    #[serde(default, skip_serializing_if = "is_false")]
    pub on_step: bool,
    /// Require the exact carried source selected by the fenced USE gesture.
    #[serde(default, skip_serializing_if = "is_false")]
    pub selected_instance: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ingredients: Vec<CraftIngredient>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MonkReward {
    pub item_source_id: Option<u32>,
    pub learn_spell: Option<String>,
    #[serde(default)]
    pub final_shrine: bool,
}

/// A guarded destination with a bounded set of live native tile predicates.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GuardedDestination {
    pub position: Position,
    pub appearance: u16,
    pub destination: Position,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<WorldRequirement>,
}

/// Test the primary destination, then its ordered alternatives.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RemoteTeleport {
    pub position: Position,
    pub appearance: u16,
    pub destination: Position,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<WorldRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<GuardedDestination>,
}

impl RemoteTeleport {
    pub fn select_destination(&self, has: impl Fn(Position, u16) -> bool) -> Option<Position> {
        let eligible = |position, appearance, requirements: &[WorldRequirement]| {
            has(position, appearance)
                && requirements
                    .iter()
                    .all(|requirement| has(requirement.position, requirement.appearance))
        };
        if eligible(self.position, self.appearance, &self.all) {
            return Some(self.destination);
        }
        self.alternatives
            .iter()
            .find(|route| eligible(route.position, route.appearance, &route.all))
            .map(|route| route.destination)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TravelRequirement {
    pub route: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_transition: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CallbackEffect {
    pub position: Position,
    pub effect: u16,
}

/// Only value-free map callbacks can be triggered by monsters.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    #[default]
    Player,
    Monster,
}
impl ActorKind {
    fn is_player(&self) -> bool {
        *self == Self::Player
    }
}

mod requirements;

/// A static native anchor or a closed mutable Ground-only prerequisite.
pub use ground_stack::GroundStackEntry as GroundStackItem;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorldRequirement {
    /// Require this authored placement to have been removed in the shared map.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    pub position: Position,
    /// Zero only for a mutable Ground stack; otherwise the legacy map appearance.
    #[serde(default, skip_serializing_if = "WorldRequirement::zero_appearance")]
    pub appearance: u16,
    /// Exact durable Ground roots, bottom first, in addition to the static anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_stack: Option<Vec<GroundStackEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<ground::GroundStackRequirement>,
}

impl<'de> Deserialize<'de> for WorldRequirement {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(default)]
            hidden: bool,
            position: Position,
            #[serde(default)]
            appearance: u16,
            #[serde(default)]
            ground_stack: Option<Vec<GroundStackEntry>>,
            #[serde(default)]
            ground: Option<ground::GroundStackRequirement>,
        }
        let wire = Wire::deserialize(deserializer)?;
        let requirement = Self {
            hidden: wire.hidden,
            position: wire.position,
            appearance: wire.appearance,
            ground_stack: wire.ground_stack,
            ground: wire.ground,
        };
        if !requirement.valid() {
            return Err(serde::de::Error::custom("invalid world requirement"));
        }
        Ok(requirement)
    }
}

impl WorldRequirement {
    fn zero_appearance(appearance: &u16) -> bool {
        *appearance == 0
    }
    pub fn position(&self) -> Position {
        self.position
    }
    pub fn valid(&self) -> bool {
        (-15..=0).contains(&self.position.floor)
            && (!self.hidden
                || (self.appearance != 0 && self.ground_stack.is_none() && self.ground.is_none()))
            && match &self.ground {
                Some(ground) => {
                    self.appearance == 0 && self.ground_stack.is_none() && ground.valid()
                }
                None => {
                    (self.appearance != 0 || self.ground_stack.is_some())
                        && self
                            .ground_stack
                            .as_ref()
                            .is_none_or(|stack| ground_stack::valid(stack))
                }
            }
    }
    pub fn is_map(&self) -> bool {
        self.appearance != 0
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Admission {
    #[serde(default)]
    pub regular_blessings: bool,
    #[serde(default)]
    pub promotion: bool,
    #[serde(default)]
    pub premium: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_equipment: Option<HeadEquipment>,
}

/// Exact item identities accepted in the head slot for a fenced passage.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HeadEquipment {
    pub items: Vec<String>,
    pub failure_message: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CombatGate {
    pub window_ms: u32,
    pub members: Vec<CombatGateMember>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct CombatGateMember {
    pub creature: String,
    pub spawn: Position,
}

impl CombatGate {
    fn valid_for(&self, callback: &Callback) -> bool {
        callback.trigger == Trigger::StepIn
            && callback.actor_kind == ActorKind::Player
            && callback.teleport.is_some()
            && callback.return_on_failure
            && callback.lever.is_none()
            && (1..=3_600_000).contains(&self.window_ms)
            && (1..=8).contains(&self.members.len())
            && self.members.iter().collect::<BTreeSet<_>>().len() == self.members.len()
            && self.members.iter().all(|member| {
                member.creature.starts_with("oteryn:creature.")
                    && (-15..=0).contains(&member.spawn.floor)
            })
    }
}

/// The lethal turn and StepIn consult the same embedded callback definitions. The boot
/// refuses invalid ones through `check`, so no gate is missing during play.
pub fn combat_gates() -> &'static [(&'static str, &'static CombatGate)] {
    static GATES: OnceLock<Vec<(&str, &CombatGate)>> = OnceLock::new();
    GATES.get_or_init(|| {
        embedded_callbacks()
            .unwrap_or_default()
            .iter()
            .filter_map(|callback| {
                Some((
                    callback.key.as_str(),
                    callback.effects.combat_gate.as_ref()?,
                ))
            })
            .collect()
    })
}

/// The boot check of the embedded callbacks and the catalogues derived from them.
pub(super) fn check() -> Result<(), String> {
    embedded_callbacks()?;
    combat_gates();
    active_disguise(&BTreeMap::new())?;
    escort::rules()?;
    ground_add::rules().map_err(|error| format!("ancient-tomb-basins.json: {error}"))?;
    light_period::shared_items()?;
    Ok(())
}

/// Predicates on the committed movement and the current character's equipment.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StepRequirements {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_positions: Vec<Position>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equipped: Option<EquippedRequirement>,
}

impl StepRequirements {
    pub fn matches_previous(&self, previous: Option<Position>) -> bool {
        self.previous_positions.is_empty()
            || previous.is_some_and(|position| self.previous_positions.contains(&position))
    }

    fn valid(&self, callback: &Callback) -> bool {
        callback.trigger == Trigger::StepIn
            && callback.actor_kind == ActorKind::Player
            && (!self.previous_positions.is_empty() || self.equipped.is_some())
            && self.previous_positions.len() <= MAX_SELECTOR_POSITIONS
            && self
                .previous_positions
                .iter()
                .collect::<BTreeSet<_>>()
                .len()
                == self.previous_positions.len()
            && self
                .previous_positions
                .iter()
                .all(|p| (-15..=0).contains(&p.floor))
            && self
                .equipped
                .as_ref()
                .is_none_or(EquippedRequirement::valid)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepEquipmentSlot {
    Head,
    Necklace,
    Container,
    Armor,
    RightHand,
    LeftHand,
    Legs,
    Feet,
    Ring,
    Ammo,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EquippedRequirement {
    pub slot: StepEquipmentSlot,
    pub items: Vec<String>,
}

impl EquippedRequirement {
    pub fn matches(&self, slot: StepEquipmentSlot, item: &str) -> bool {
        self.slot == slot && self.items.iter().any(|key| key == item)
    }

    fn valid(&self) -> bool {
        !self.items.is_empty()
            && self.items.len() <= MAX_EFFECTS
            && self.items.iter().collect::<BTreeSet<_>>().len() == self.items.len()
            && self
                .items
                .iter()
                .all(|item| item.starts_with("oteryn:item.") && super::valid_quest_key(item))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Callback {
    /// Live Character predicates, evaluated by the fenced receipt owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission: Option<Admission>,
    pub key: String,
    pub quest: String,
    pub trigger: Trigger,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_requirements: Option<StepRequirements>,
    #[serde(default, skip_serializing_if = "ActorKind::is_player")]
    pub actor_kind: ActorKind,
    pub selector: Selector,
    /// Bounded same-floor tool reach for large authored world targets.
    #[serde(
        default = "default_use_range",
        skip_serializing_if = "is_default_use_range"
    )]
    pub use_range: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disguise: Option<Disguise>,
    /// Both lever appearances. None for a step tile. One-way levers refuse their second use.
    pub lever: Option<[u16; 2]>,
    pub reversible: bool,
    /// Durable requirements and inputs apply on opening; closing is a value-free map action.
    #[serde(default, skip_serializing_if = "is_false")]
    pub opening_only: bool,
    /// A personal progress write must carry the registered native world occurrence.
    #[serde(default, skip_serializing_if = "is_false")]
    pub requires_world_admission: bool,
    pub passages: Vec<Passage>,
    pub teleport: Option<Position>,
    /// Source cardinal direction (north/east/south/west = 0/1/2/3) after teleport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<u8>,
    #[serde(default, skip_serializing_if = "CallbackEffectSet::is_empty")]
    pub effects: CallbackEffectSet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_teleport: Option<RemoteTeleport>,
    pub storage: Vec<Storage>,
    /// Explicit defaults for newly declared, writable progress tracks. Legacy callbacks omit this.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub track_initials: BTreeMap<String, i64>,
    /// Evaluated with SET_NOW against the fenced writer transaction clock.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state_ops: Vec<super::reward_callbacks::StateOperation>,
    /// Transaction-clock operations use the same bounded evaluator as NPC rewards.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state_operations: Vec<super::reward_callbacks::StateOperation>,
    /// Opening predicates for value-free map puzzles, evaluated under the Channel turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub world_requirements: Vec<WorldRequirement>,
    /// Checked against the progression owner in the same fenced quest transaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_level: Option<u32>,
    /// Rechecked through the existing transaction-bound Premium owner.
    #[serde(default, skip_serializing_if = "is_false")]
    pub requires_premium: bool,
    /// Current durable character facts, bound to the native world admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_requirements: Option<CharacterRequirements>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_change: Option<String>,
    /// Own-character completion, checked under the same native writer fence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_completed_quests: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experience: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub completes: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub premium_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monk_reward: Option<MonkReward>,
    pub offerings: Vec<Offering>,
    /// Carried prerequisites retained under the same Character/custody locks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub present: Vec<super::reward_callbacks::ItemAmount>,
    /// Completed native transport receipts; no caller can substitute a location for payment.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_travel: Vec<TravelRequirement>,
    #[serde(default)]
    pub item_on_target: Option<ItemOnTarget>,
    pub return_on_failure: bool,
    /// Explicit recovery landing for a refused STEP; absent preserves its origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_teleport: Option<Position>,
    pub failure_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_rule: Option<NativeRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_reward: Option<super::reward_callbacks::ItemReward>,
    /// Explicit atomic item/outfit combination; legacy mixed fields remain invalid.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reward_bundle: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub achievements: Vec<String>,
    /// Route this overlay only during its declared phase; durable storage guards still authorize it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activation: Option<super::reward_callbacks::TrackRequirement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirements: Option<super::reward_callbacks::RewardRequirements>,
    pub sources: Vec<String>,
}

impl Callback {
    /// Whether an item of a World change stands at the one place this row names.
    #[must_use]
    pub fn is_world_change_station(&self, at: Position, appearance: u16) -> bool {
        self.world_change.is_some()
            && self.trigger == Trigger::Use
            && self.requires_world_admission
            && self.selector.position == Some(at)
            && self.selector.appearance == Some(appearance)
    }

    /// Exact map placement sampled with a retained obsidian knife.
    #[must_use]
    pub fn skinning_target(&self) -> Option<NativeSelector> {
        let tool = self.item_on_target.as_ref()?;
        if self.trigger != Trigger::Use
            || self.actor_kind != ActorKind::Player
            || !self.requires_world_admission
            || !self.has_personal_state()
            || !tool.selected_instance
            || !tool.reusable
            || tool.count != FACTS.skinning_count
            || tool.item != FACTS.skinning_knife
            || !tool.alternatives.is_empty()
            || tool.target_remove
        {
            return None;
        }
        if let Some(native) = &self.selector.native {
            return Some(native.clone());
        }
        Some(NativeSelector {
            position: self.selector.position?,
            ordinal: u8::try_from(self.selector.ordinal?).ok()?,
            appearance: self.selector.appearance?,
        })
    }

    /// A bare use that teleports the player and changes nothing on the map or in the bag.
    pub fn only_carries_its_user(&self) -> bool {
        let effects = &self.effects;
        self.trigger == Trigger::Use
            && self.actor_kind == ActorKind::Player
            && self.teleport.is_some()
            && self.remote_teleport.is_none()
            && self.lever.is_none()
            && self.passages.is_empty()
            && self.offerings.is_empty()
            && self.item_on_target.is_none()
            && self.item_reward.is_none()
            && self.world_requirements.is_empty()
            && effects.iter().next().is_none()
            && **effects
                == CallbackEffects {
                    teleport_effect: effects.teleport_effect,
                    teleport_departure_effect: effects.teleport_departure_effect,
                    achievement_at: effects.achievement_at.clone(),
                    ..CallbackEffects::default()
                }
    }

    /// Crystal's return use changes only the switch; its opening timers keep running.
    pub fn chayenne_timed_lever(&self) -> bool {
        self.key == FACTS.realm_trial
            && self.quest == FACTS.realm_quest
            && self.selector.action == Some(FACTS.realm_action)
            && self.trigger == Trigger::Use
            && self.reversible
            && self.lever.is_some()
            && self.effects.reset_after_ms.is_some()
            && self.effects.passages_reset_after_ms.is_some()
    }

    pub fn head_equipment(&self) -> Option<&HeadEquipment> {
        self.admission.as_ref()?.head_equipment.as_ref()
    }

    pub fn operations(&self) -> impl Iterator<Item = &super::reward_callbacks::StateOperation> {
        self.state_ops.iter().chain(&self.state_operations)
    }

    pub fn operation_count(&self) -> usize {
        self.state_ops.len() + self.state_operations.len()
    }

    pub fn has_state(&self) -> bool {
        !self.storage.is_empty() || self.operation_count() != 0
    }
    pub fn has_state_writes(&self) -> bool {
        !self.is_read_only()
            && (self
                .storage
                .iter()
                .any(|state| !state.preserve && !state.read_only)
                || self.operations().any(state_operations::mutates))
    }
    /// Each accepted use has its own ordinary MINT occurrence, guarded by an
    /// elapsed-time predicate and timestamp write in that same transaction.
    pub fn has_repeating_clock(&self) -> bool {
        state_operations::refreshes_clock(self)
    }
}

fn default_use_range() -> u8 {
    1
}
fn is_default_use_range(value: &u8) -> bool {
    *value == 1
}

const ORDINARY_COFFIN: &str = FACTS.ordinary_coffin;
const ORDINARY_COFFIN_SIDE: &str = FACTS.ordinary_side;
const WEAKENED_COFFIN: &str = FACTS.weakened_coffin;
const WEAKENED_COFFIN_SIDE: &str = FACTS.weakened_side;

pub const VAMPIRE_COFFIN_QUESTLINE: &str = FACTS.coffin_questline;

/// The encounter variant frozen by the quest transition at either coffin piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VampireCoffinKind {
    Ordinary,
    Weakened,
}

impl VampireCoffinKind {
    pub fn for_callback(key: &str) -> Option<Self> {
        match key {
            ORDINARY_COFFIN | ORDINARY_COFFIN_SIDE => Some(Self::Ordinary),
            WEAKENED_COFFIN | WEAKENED_COFFIN_SIDE => Some(Self::Weakened),
            _ => None,
        }
    }
}

impl Callback {
    #[must_use]
    pub fn admits_direct_use(&self, actor: Position) -> bool {
        self.direct_native_tool_anchor()
            .is_some_and(|anchor| anchor.position == actor)
            || self
                .effects
                .direct_use_area
                .is_some_and(|[minimum, maximum]| {
                    actor.floor == minimum.floor
                        && (minimum.x..=maximum.x).contains(&actor.x)
                        && (minimum.y..=maximum.y).contains(&actor.y)
                })
    }

    /// Direct use requires the player to stand on the exact native anchor.
    #[must_use]
    pub fn direct_native_tool_anchor(&self) -> Option<&NativeSelector> {
        self.selector.native.as_ref().filter(|_| {
            self.trigger == Trigger::Use
                && self.actor_kind == ActorKind::Player
                && self.requires_world_admission
                && self.item_on_target.as_ref().is_some_and(|tool| {
                    tool.selected_instance
                        && if self.effects.direct_native_exchange {
                            self.teleport.is_none()
                                && !tool.reusable
                                && tool.count == 1
                                && tool.replacement.is_some()
                                && tool.target_replacement.is_none()
                                && !tool.target_remove
                                && tool.ingredients.is_empty()
                        } else {
                            self.use_range == 0 && self.teleport.is_some() && tool.reusable
                        }
                })
        })
    }

    /// A garlic offering selects the alternate encounter on the same coffin.
    pub fn vampire_coffin_fallback(&self) -> Option<&'static str> {
        match self.key.as_str() {
            WEAKENED_COFFIN => Some(ORDINARY_COFFIN),
            WEAKENED_COFFIN_SIDE => Some(ORDINARY_COFFIN_SIDE),
            _ => None,
        }
    }

    pub fn encounter_reservation_key(&self) -> &str {
        if VampireCoffinKind::for_callback(&self.key).is_some() {
            ORDINARY_COFFIN
        } else {
            &self.key
        }
    }

    /// Uses the same-floor Chebyshev rule; legacy callbacks retain one-cell reach. A far use
    /// ends at the edge of the screen: never more than 5 rows (Crystal Actions::canUseFar).
    #[must_use]
    pub fn reaches(&self, actor: Position, target: Position) -> bool {
        (self.fixed_horn_target() && self.selector.position == Some(target))
            || actor.floor == target.floor
                && actor.x.abs_diff(target.x) <= u16::from(self.use_range)
                && actor.y.abs_diff(target.y) <= u16::from(self.use_range.min(5))
    }

    /// Whether the use also needs a free line to its target.
    #[must_use]
    pub fn far_use(&self) -> bool {
        self.use_range > 2
    }

    pub fn fixed_horn_target(&self) -> bool {
        FACTS.horn_targets.contains(&self.key.as_str())
    }

    /// A guarded native door delegates its transform and entry to the door owner.
    pub fn opens_quest_door(&self) -> bool {
        self.is_read_only()
            && self
                .character_requirements
                .as_ref()
                .is_some_and(|gate| gate.outfit_addon.is_some())
            && self.effects.transform.is_some()
    }

    /// A pure quest-state predicate, with no Quest mutation or receipt.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        (!self.storage.is_empty() || self.has_equipped_head_requirement())
            && self.operation_count() == 0
            && (self.storage.iter().all(|storage| storage.read_only)
                || self.legacy_phantom_army_passage())
    }

    pub fn has_equipped_head_requirement(&self) -> bool {
        self.character_requirements
            .as_ref()
            .is_some_and(CharacterRequirements::has_equipped_head)
    }

    // Crystal movements_teleport.lua:8-25 only reads the access flag. Main-era
    // content encoded the equality check as a write back to the same value.
    fn legacy_phantom_army_passage(&self) -> bool {
        FACTS.battle_passages.contains(&self.key.as_str())
            && self.quest == FACTS.children_quest
            && self.trigger == Trigger::StepIn
            && matches!(self.storage.as_slice(), [storage]
                if storage.track == FACTS.teleport_access
                    && [storage.minimum, storage.maximum, storage.set] == FACTS.access_bounds
                    && !storage.read_only
                    && !storage.preserve
                    && !storage.increment
                    && !storage.at_least
                    && storage.set_if.is_none()
                    && storage.add.is_none())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    #[serde(default, deserialize_with = "present_provenance")]
    provenance: Option<Provenance>,
    callbacks: Vec<Callback>,
    #[serde(default)]
    light_period_items: Vec<light_period::Binding>,
}

/// An entry document names its own provenance. Hand-listed documents take it
/// from their registration and refuse the field.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Provenance {
    Authored,
}

/// Only an absent field means no provenance; a written `null` is refused.
fn present_provenance<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Provenance>, D::Error> {
    Provenance::deserialize(deserializer).map(Some)
}

const NEW_FRONTIER_PRISON_CALLBACKS: &str =
    include_str!("../../../../../content/quests/world-callbacks/new-frontier-mission-eight.json");

const SECRET_LIBRARY_CALLBACKS: &str =
    include_str!("../../../../../content/quests/world-callbacks/q115-secret-library.json");

fn exact_library_phase(callback: &Callback) -> bool {
    static LIBRARY: OnceLock<Vec<Callback>> = OnceLock::new();
    callback.quest == FACTS.library_quest
        && callback.key.starts_with(FACTS.library_prefix)
        && LIBRARY
            .get_or_init(|| {
                serde_json::from_str::<Document>(SECRET_LIBRARY_CALLBACKS)
                    .map(|document| document.callbacks)
                    .unwrap_or_default()
            })
            .contains(callback)
}

/// Shared World prerequisites for exact native source callbacks. Ordinary quest
/// travel and exits remain independent of these event-only predicates.
pub fn world_change_requirement(key: &str) -> Option<(&'static str, Option<u8>)> {
    if super::hive_access::gate(key).is_some() {
        return Some((FACTS.hive, None));
    }
    match key {
        _ if FACTS.tinder_entries.contains(&key) => Some((FACTS.tinder_event, None)),
        _ if FACTS.creep_exits.contains(&key) => None,
        _ if key.starts_with(FACTS.creep_prefix) => Some((FACTS.creep_event, None)),
        _ if FACTS.serpent_entries.contains(&key) => {
            Some((FACTS.serpent_event, Some(FACTS.serpent_stage)))
        }
        _ if key == FACTS.grimvale_entry => Some((FACTS.grimvale_event, None)),
        _ if key == FACTS.roshamuul_entry => {
            Some((FACTS.roshamuul_event, Some(FACTS.traverse_stage)))
        }
        _ if FACTS.upper_entries.contains(&key) => {
            Some((FACTS.roshamuul_event, Some(FACTS.upper_stage)))
        }
        _ if key == FACTS.tower_entry => Some((FACTS.tower_event, None)),
        _ if key == FACTS.poacher_entry => Some((FACTS.poacher_event, None)),
        _ if key == FACTS.observe_game => Some((FACTS.poacher_event, Some(FACTS.observe_stage))),
        _ if FACTS.deepling_bosses.contains(&key) => {
            Some((FACTS.deepling_event, Some(FACTS.deepling_stage)))
        }
        _ => None,
    }
}

/// Ballot outcomes are mutually exclusive within one topic.
pub fn civic_alternatives(left: &Callback, right: &Callback) -> bool {
    use oteryn_gameplay_world_change::owner::civic::rathleton;
    left.selector == right.selector
        && left.trigger == Trigger::StepIn
        && right.trigger == Trigger::StepIn
        && !left.has_personal_state()
        && !right.has_personal_state()
        && rathleton().is_some_and(|election| {
            matches!((election.route(&left.key), election.route(&right.key)),
                (Some(a), Some(b)) if a.topic == b.topic && a.choice != b.choice)
        })
}

/// Only these admitted map USE receipts contribute to the cooperative campaign.
pub fn cooperative_contribution(key: &str) -> Option<(&'static str, u8)> {
    match key {
        _ if key == FACTS.mortar => Some((FACTS.roshamuul_event, FACTS.mortar_stage)),
        _ if key == FACTS.resonance => Some((FACTS.roshamuul_event, FACTS.resonance_stage)),
        _ => None,
    }
}

impl Callback {
    /// A fenced single-player STEP may stage inside its own bounded room.
    /// Runtime admission still rejects every other player in that room.
    #[must_use]
    pub fn personal_room_entry(&self) -> Option<Position> {
        let encounter = self.effects.encounter.as_ref()?;
        let [member] = encounter.players.as_slice() else {
            return None;
        };
        (self.requires_world_admission
            && self.has_personal_state()
            && self.actor_kind == ActorKind::Player
            && self.trigger == Trigger::StepIn
            && (encounter.timing.is_none() || personal_trial::solo_room(self))
            && self.selector.position == Some(member.from))
        .then_some(member.from)
    }

    /// A stateless player teleport can qualify directly on the live character level.
    pub fn level_only_step(&self) -> Option<u32> {
        self.minimum_level.filter(|_| {
            self.trigger == Trigger::StepIn
                && self.actor_kind == ActorKind::Player
                && !self.has_personal_state()
                && self.teleport.is_some()
                && self.selector.position.is_some()
                && (self.selector.ordinal == Some(0) || vengoth_entrance(&self.key).is_some())
                && self.return_on_failure
        })
    }

    /// Canary action_horn.lua:38-50: mammoth progress requires a currently active
    /// Drunk condition, never the historical mead counters or a cached quest flag.
    pub fn requires_live_drunk(&self) -> bool {
        self.key == FACTS.mammoth
    }
}

/// Closed read-only source gates. They create no synthetic personal quest state.
pub fn stateless_ground_requirements(key: &str) -> Option<Vec<WorldRequirement>> {
    (key == nomads_window::KEY).then(nomads_window::requirements)
}

/// Read the same closed content shape at boot and at the durable mutation boundary.
/// Read the same catalogue-scoped bindings at dispatch and under the durable writer.
pub fn load_for(catalogue: &QuestStateCatalogue) -> Result<Vec<Callback>, String> {
    Ok(resolved_callbacks(catalogue)?.to_vec())
}

/// Borrow the validated callback records for this exact immutable catalogue.
pub fn resolved_callbacks(catalogue: &QuestStateCatalogue) -> Result<&[Callback], String> {
    match catalogue.authored_world_callbacks() {
        Some(callbacks) => Ok(callbacks),
        None => embedded_callbacks(),
    }
}

pub fn load() -> Result<Vec<Callback>, String> {
    Ok(embedded_callbacks()?.to_vec())
}

/// The complete immutable base callback set used to check published ownership.
pub fn embedded_callbacks() -> Result<&'static [Callback], String> {
    // Durable quest writers also consult the base callbacks for ownership checks.
    static CALLBACKS: OnceLock<Result<Vec<Callback>, String>> = OnceLock::new();
    CALLBACKS
        .get_or_init(load_embedded_callbacks)
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

const DREAM_COURTS_ENCOUNTERS: &str =
    include_str!("../../../../../content/quests/world-callbacks/dream-courts-encounters.json");

fn exact_timed_encounter(callback: &Callback) -> bool {
    if !matches!(
        callback
            .effects
            .encounter
            .as_ref()
            .and_then(|encounter| encounter.phase.as_ref()),
        Some(EncounterPhase::TimedInteraction(_))
    ) {
        return false;
    }
    static WITNESSES: OnceLock<Option<Document>> = OnceLock::new();
    WITNESSES
        .get_or_init(|| serde_json::from_str(DREAM_COURTS_ENCOUNTERS).ok())
        .as_ref()
        .is_some_and(|document| document.schema == 1 && document.callbacks.contains(callback))
}

fn load_embedded_callbacks() -> Result<Vec<Callback>, String> {
    load_callback_documents(
        crate::r4_entries::R4_WORLD_CALLBACKS,
        crate::r4_entries::R4_NATIVE_COUNTERPARTS,
    )
}

fn load_callback_documents(
    entries: &[(&str, &str)],
    counterpart_entries: &[(&str, &str)],
) -> Result<Vec<Callback>, String> {
    let mut callbacks = parse(EMBEDDED)?;
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/n4-yalahar-mechanisms.json"
    ))?);
    callbacks.extend(parse(INQUISITION_WARDS)?);
    callbacks.extend(parse(
        &serde_json::json!({"schema":1,"callbacks":[court_warlock::callback()?]}).to_string(),
    )?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/nomads-land.json"
    ))?);
    callbacks.extend(parse(SECRET_LIBRARY_CALLBACKS)?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/questpc5-nomads-cabinet.json"
    ))?);
    callbacks.extend(parse(
        &serde_json::json!({"schema":1,"callbacks":[nomads_window::callback()?]}).to_string(),
    )?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/ape-city.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/beginning.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/beregar-railway.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/bigfoot-gnomebase.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/black-knight-chamber.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/calassa-comb-door.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/children-grease.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/cradle-of-monsters.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/cwdoor-world-routes.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/crystal-wand.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m39-stories.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/cursed-crystal.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/podzilla-room-actions.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/postman.json"
    ))?);
    callbacks.extend(parse(DREAM_COURTS_ENCOUNTERS)?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/dangerous-depths-start.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/demon-oak.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/dream-courts.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/engenc2-cults.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m09-treasure.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/gnome-dailies.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/gravedigger-of-drefia.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/great-dragon-hunt.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/hive-cells.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/hot-cuisine-books.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/ice-islands-ritual.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/ice-islands-seals.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/insectoid-outfits.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/isle-of-evil.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/l6-ancient-instruments.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/l6-item-rewards.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/l6-tools.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/l6-world-puzzles.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/l6-tomb-rooms.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/ancient-tomb-wall.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/shared-access-callbacks.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/native-scene-callbacks.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/shared-outfit-callbacks.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/questpc7-world-callbacks.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/the-new-frontier-arena.json"
    ))?);
    callbacks.extend(parse(NEW_FRONTIER_PRISON_CALLBACKS)?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/q115-feaster.json"
    ))?);
    callbacks.extend(super::world_change_journals::callbacks()?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-dreamer-levers.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-dreamer-riddle.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-lion-offerings.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-machinery-burn.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-machinery-catapults.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-machinery-repairs.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-machinery-wheels.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-realm-trial.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/m07-too-hot-columns.json"
    ))?);
    callbacks.extend(parse(arbaziloth::DOCUMENT)?);
    callbacks.extend(parse(shared_offerings::DOCUMENT)?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/oramond-machines.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/oramond-native-roots.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/orcsoberfest.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/oramond-survey.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/qc-chests.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/qc-lizard-sanctuary.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/qc-twenty-miles.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/qm48-mammoth.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/rathleton-civic.json"
    ))?);
    callbacks.push(super::barbarian_mead::callback()?);
    callbacks.extend(parse(light_period::CLOCK_CALLBACKS)?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/q115-rookie-guard.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/qd-steal-from-thieves.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/qready1-crafts.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/roshamuul.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/feaster-phase-routes.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/what-a-foolish-quest.json"
    ))?);
    let (coffin_variants, quest_contacts): (Vec<_>, Vec<_>) = parse(include_str!(
        "../../../../../content/quests/world-callbacks/quest-contacts.json"
    ))?
    .into_iter()
    .partition(|callback| callback.vampire_coffin_fallback().is_some());
    callbacks.extend(quest_contacts);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/rotten-blood.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/rottin-wood.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/royal-bounacean-advisor.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/sea-of-light.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/shadows-of-yalahar.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/source-outfits.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/spirithunters.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/stealth-ring.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/steel-helmet.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/step-in-transitions.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/strong-potions.json"
    ))?);
    callbacks.extend(parse_with_provenance(
        include_str!("../../../../../content/quests/world-callbacks/lantern-standard.json"),
        true,
    )?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/the-first-dragon.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/targuna-arrival.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/threatened-dreams-mosaic-treasure.json"
    ))?);
    callbacks.extend(parse_with_provenance(
        include_str!("../../../../../content/quests/world-callbacks/wrath-city.json"),
        true,
    )?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/hunting-tasks.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/sea-serpent.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/tibia-tales.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/tinder-box.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/too-hot-finale.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/too-hot-repairs.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/troll-sabotage.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/cartography-101.json"
    ))?);
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/world-callbacks/unnatural-selection-journey.json"
    ))?);
    callbacks.extend(parse_with_provenance(
        include_str!("../../../../../content/quests/world-callbacks/courtyard-sightline.json"),
        true,
    )?);
    callbacks.extend(parse_with_provenance(
        include_str!("../../../../../content/quests/world-callbacks/wrath-payback.json"),
        true,
    )?);
    callbacks.extend(super::carried_step::callbacks());
    callbacks.extend(super::children_puzzle::callbacks());
    callbacks.extend(super::column_puzzle::BOARD.callbacks()?);
    callbacks.extend(super::shared_switches::callbacks());
    callbacks.extend(parse_with_provenance(
        include_str!("../../../../../content/quests/authored-world-callbacks.json"),
        true,
    )?);
    callbacks.retain(|callback| super::in_runtime_scope(&callback.quest));
    bindings::apply(&mut callbacks)?;
    let tinder_entry = callbacks
        .iter()
        .find(|callback| callback.key == FACTS.tinder_entries[0])
        .map(seasonal::tinder_box_entry);
    callbacks.extend(tinder_entry);
    let mut native_callbacks = vec![
        super::rotten_blood::altar_callback(),
        super::schrodinger_island::callback(),
    ];
    native_callbacks.extend(super::elvenbane::callbacks());
    native_callbacks.extend(super::last_creep_native::callbacks()?);
    native_callbacks.extend(super::nimmersatt::callbacks()?);
    native_callbacks.extend_from_slice(super::lightbearer::callbacks()?);
    native_callbacks.extend(super::fire_feathered_native::callbacks());
    native_callbacks.extend(super::goblin_merchant::callbacks()?);
    native_callbacks.extend(super::shared_world_progress::callbacks());
    native_callbacks.extend(super::hive_access::callbacks());
    native_callbacks.push(super::dreamer_carrot::callback());
    native_callbacks.push(super::dreamer_death_ring::reset_callback());
    native_callbacks.extend(super::dreamer_fire_bug::callbacks());
    native_callbacks.extend_from_slice(tool_outcomes::shared()?);
    native_callbacks.push(super::koshei_amulet::callback()?);
    native_callbacks.extend(super::koshei_amulet::catacomb_access()?);
    native_callbacks.push(super::targuna_ram::callback()?);
    native_callbacks.push(nomads_land::callback()?);
    native_callbacks.extend(super::ice_seal_paint::callbacks()?);
    native_callbacks.push(super::source_world_objects::uneasy_crystal());
    native_callbacks.extend(super::rotten_blood::flames::callbacks());
    native_callbacks.extend(super::rottin_walls::callbacks());
    native_callbacks.extend(super::source_world_objects::lions_amphora());
    native_callbacks.extend(super::source_world_objects::lions_flowers());
    if callbacks.len() > MAX_RUNTIME_CALLBACKS.saturating_sub(native_callbacks.len()) {
        return Err("callback bounds including native source callbacks".into());
    }
    callbacks.extend(native_callbacks);
    callbacks.extend(super::deepling_boss_access::callbacks(&callbacks)?);
    let keys: BTreeSet<_> = callbacks.iter().map(|c| &c.key).collect();
    if keys.len() != callbacks.len() {
        return Err(format!(
            "duplicate callback across registries: {:?}",
            callbacks
                .iter()
                .enumerate()
                .find(|(i, c)| callbacks[..*i].iter().any(|prior| prior.key == c.key))
                .map(|(_, c)| &c.key)
        ));
    }
    if callbacks.len() > MAX_RUNTIME_CALLBACKS {
        return Err("callback bounds including native access".into());
    }
    callbacks.extend(parse(include_str!(
        "../../../../../content/quests/questl2-djinn-world.json"
    ))?);
    if callbacks.len() > MAX_RUNTIME_CALLBACKS {
        return Err("callback bounds including djinn access".into());
    }
    callbacks.extend(
        coffin_variants
            .into_iter()
            .filter(|callback| super::in_runtime_scope(&callback.quest)),
    );
    callbacks.extend(parse(spike_mound::DOCUMENT)?);
    let shared_count = callbacks.len();
    let mut owners = Vec::new();
    for &(name, text) in entries {
        let added = parse_entry(text).map_err(|error| format!("{name}: {error}"))?;
        if callbacks.len() + added.len() > MAX_EMBEDDED_CALLBACKS {
            return Err(format!("{name}: callback runtime registry bounds"));
        }
        if added
            .iter()
            .any(|callback| !super::in_runtime_scope(&callback.quest))
        {
            return Err(format!("{name}: callback outside runtime scope"));
        }
        owners.extend(added.iter().map(|callback| (callback.key.clone(), name)));
        callbacks.extend(added);
    }
    let named = |error| crate::r4_entries::name_entries(error, &owners);
    counterparts::apply(&mut callbacks, counterpart_entries).map_err(named)?;
    for (index, callback) in callbacks.iter().enumerate().skip(shared_count) {
        validate_entry_ownership(callback, callbacks[..index].iter()).map_err(named)?;
    }
    callbacks.sort_by(|left, right| left.key.cmp(&right.key));
    Ok(callbacks)
}

mod selector_gates;

/// Validate callback data with the same closed rules used by the World registry.
pub fn validate_callbacks(callbacks: &[Callback]) -> Result<(), String> {
    let callbacks = parse(&serde_json::json!({"schema":1,"callbacks":callbacks}).to_string())?;
    validate_definition_targets(&callbacks)
}

fn validate_definition_targets(callbacks: &[Callback]) -> Result<(), String> {
    match shared_definition_target(callbacks) {
        Some((left, right)) => Err(format!(
            "{left} and {right}: duplicate definition-target callback tool"
        )),
        None => Ok(()),
    }
}

/// The keys of two rows that accept one tool on one target definition.
pub(super) fn shared_definition_target(callbacks: &[Callback]) -> Option<(&str, &str)> {
    let mut owners = BTreeMap::new();
    for callback in callbacks {
        if let (Some(target), Some(tool)) = (
            &callback.selector.target_definition,
            &callback.item_on_target,
        ) {
            for source in std::iter::once(&tool.item).chain(&tool.alternatives) {
                if let Some(first) = owners.insert((target, source), callback.key.as_str()) {
                    return Some((first, callback.key.as_str()));
                }
            }
        }
    }
    None
}

/// Whether two rows of one selector never answer the same use.
fn answer_apart(peer: &Callback, callback: &Callback) -> bool {
    let coffin_pair = peer.vampire_coffin_fallback() == Some(callback.key.as_str())
        || callback.vampire_coffin_fallback() == Some(peer.key.as_str());
    let separate_mounds = spike_mound::chances(peer)
        .zip(spike_mound::chances(callback))
        .is_some_and(|(a, b)| a.end() < b.start() || b.end() < a.start());
    let distinct_live_appearances = peer
        .effects
        .source_appearance
        .zip(callback.effects.source_appearance)
        .is_some_and(|(first, second)| first != second);
    coffin_pair
        || separate_tool_uses(peer, callback)
        || route_achievement::pair(peer, callback).is_some()
        || scene::machine::separate_inputs(peer, callback)
        || effects::disjoint_operands(peer, callback)
        || separate_mounds
        || distinct_live_appearances
        || random_outcome::paired(peer, callback)
        || harm::separate_bands(peer, callback)
        || target_range::separate_targets(peer, callback)
        || phase::exclusive(peer, callback)
        || puzzle::distinct_forms(peer, callback)
        || civic_alternatives(peer, callback)
        || super::first_pull::step(peer, callback).is_some()
        || phase::disjoint(peer, callback)
        || phase::hoard_reentry_pair(peer, callback)
        || guarded_routes::disjoint(callback, peer)
        || (selector_gates::disjoint(peer, callback)
            && selector_partitions::disjoint(peer, callback))
}

fn validate_entry_ownership<'a>(
    callback: &Callback,
    peers: impl Iterator<Item = &'a Callback>,
) -> Result<(), String> {
    for peer in peers {
        // The runtime tells rows of one selector apart by the same rules as within one file.
        let apart = callback.selector == peer.selector && answer_apart(peer, callback);
        if shares_ownership(callback, peer) || (shares_event(callback, peer) && !apart) {
            return Err(format!(
                "callback {} conflicts with {}",
                callback.key, peer.key
            ));
        }
    }
    Ok(())
}

/// Both rows claim one key, mount or outfit.
pub(super) fn shares_ownership(left: &Callback, right: &Callback) -> bool {
    let mounts = left
        .effects
        .mount_reward
        .as_ref()
        .zip(right.effects.mount_reward.as_ref());
    let outfits = left
        .effects
        .outfit_reward
        .as_ref()
        .zip(right.effects.outfit_reward.as_ref());
    left.key == right.key
        || mounts.is_some_and(|(left, right)| left.mount == right.mount)
        || outfits.is_some_and(|(left, right)| left == right)
}

// USE partitions bare clicks from selected inventory instances before checking
// storage. A native station may therefore offer both commands in the same phase.
fn separate_tool_uses(left: &Callback, right: &Callback) -> bool {
    let (bare, tool) = match (&left.item_on_target, &right.item_on_target) {
        (None, Some(tool)) => (left, tool),
        (Some(tool), None) => (right, tool),
        _ => return false,
    };
    tool.selected_instance
        && bare.effects.storage_branch
        && left.trigger == Trigger::Use
        && right.trigger == Trigger::Use
        && left.actor_kind == ActorKind::Player
        && right.actor_kind == ActorKind::Player
        && left.quest == right.quest
        && left.selector.native.is_some()
        && left.selector == right.selector
}

/// Both rows can answer one World event.
pub(super) fn shares_event(left: &Callback, right: &Callback) -> bool {
    left.trigger == right.trigger
        && selectors_share_event(&left.selector, &right.selector)
        && !separate_tool_uses(left, right)
        && !super::quest_scripts::credits(&left.key)
        && !super::quest_scripts::credits(&right.key)
}

fn selectors_share_event(left: &Selector, right: &Selector) -> bool {
    let compatible = |a: Option<u16>, b: Option<u16>| a.is_none() || b.is_none() || a == b;
    let shared_legacy_anchor = (left.unique.is_some() && left.unique == right.unique)
        || (left.action.is_some() && left.action == right.action)
        || (left.position.is_some() && right.position.is_some());
    left.native
        .as_ref()
        .is_some_and(|native| native_shares_event(native, right))
        || right
            .native
            .as_ref()
            .is_some_and(|native| native_shares_event(native, left))
        || (shared_legacy_anchor
            && compatible(left.unique, right.unique)
            && compatible(left.action, right.action)
            && compatible(left.ordinal, right.ordinal)
            && compatible(left.appearance, right.appearance)
            && (left.position.is_none()
                || right.position.is_none()
                || left
                    .position
                    .into_iter()
                    .chain(left.position_aliases.iter().copied())
                    .any(|position| right.matches_position(position))))
}

fn native_shares_event(native: &NativeSelector, selector: &Selector) -> bool {
    selector
        .native
        .as_ref()
        .is_some_and(|other| native.position == other.position && native.ordinal == other.ordinal)
        || (selector.unique.is_none()
            && selector.action.is_none()
            && selector.position.is_some()
            && selector.matches_position(native.position)
            && selector
                .ordinal
                .is_none_or(|ordinal| ordinal == u16::from(native.ordinal))
            && selector
                .appearance
                .is_none_or(|appearance| appearance == native.appearance))
}

fn validate_registry(callbacks: &[Callback]) -> Result<(), String> {
    // The two exact alternate routes share the existing coffin selectors.
    let coffin_variants = callbacks
        .iter()
        .filter(|callback| callback.vampire_coffin_fallback().is_some())
        .count();
    let spike = spike_mound::published_count(callbacks)?;
    if coffin_variants > MAX_COFFIN_RECOVERY_VARIANTS
        || spike > spike_mound::MAX_PUBLISHED
        || callbacks.len() - coffin_variants - spike > MAX_RUNTIME_CALLBACKS
    {
        return Err("callback runtime registry bounds".into());
    }
    let mut keys = BTreeSet::new();
    validate_definition_targets(callbacks)?;
    super::callback_gates::check_registry(callbacks)?;
    super::entry_cooldowns::check_registry(callbacks)?;
    super::live_targets::check_registry(callbacks)?;
    endurance::check_registry(callbacks)?;
    target_range::check_registry(callbacks)?;
    let mut selectors = BTreeMap::<Vec<u8>, Vec<&Callback>>::new();
    let mut startup_targets = BTreeSet::new();
    for callback in callbacks {
        if callback.effects.startup_transform.is_some()
            && !callback
                .selector
                .native
                .as_ref()
                .is_some_and(|target| startup_targets.insert((target.position, target.ordinal)))
        {
            return Err(format!(
                "callback {}: duplicate startup transform target",
                callback.key
            ));
        }
        if !random_outcome::valid_pair(callback, callbacks) {
            return Err(format!(
                "callback {}: invalid random callback pair",
                callback.key
            ));
        }
        if let Some(fallback) = callback.vampire_coffin_fallback()
            && !callbacks.iter().any(|ordinary| {
                ordinary.key == fallback
                    && ordinary.quest == callback.quest
                    && ordinary.selector == callback.selector
                    && ordinary.storage.len() == callback.storage.len()
                    && ordinary
                        .storage
                        .iter()
                        .any(|gate| gate.track == VAMPIRE_COFFIN_QUESTLINE)
                    && ordinary
                        .storage
                        .iter()
                        .zip(&callback.storage)
                        .all(|(first, paid)| {
                            if first.track == VAMPIRE_COFFIN_QUESTLINE {
                                let mut recovery = first.clone();
                                recovery.maximum = recovery.set;
                                first.set > first.maximum
                                    && recovery.minimum == first.maximum
                                    && recovery == *paid
                            } else {
                                first == paid
                            }
                        })
            })
        {
            return Err(format!(
                "callback {}: weakened coffin requires its matching source selector",
                callback.key
            ));
        }
        if callback
            .item_on_target
            .as_ref()
            .is_some_and(|item| item.selected_instance)
            && !callback.requires_world_admission
        {
            return Err(format!(
                "callback {}: selected callback source requires World admission",
                callback.key
            ));
        }
        if callback.item_reward.is_some() && callback.effects.item_reward.is_some() {
            return Err(format!(
                "callback {}: duplicate item reward participant",
                callback.key
            ));
        }
        if !keys.insert(&callback.key) {
            return Err(format!(
                "callback {}: duplicate callback across registries",
                callback.key
            ));
        }
        // Dispatch excludes script credits from both use and step selection. Their
        // keys are still unique, even when several dice outcomes name the same tile.
        if callback.selector.target_definition.is_some()
            || super::live_targets::of(&callback.key).is_some()
            || super::quest_scripts::credits(&callback.key)
        {
            continue;
        }
        let bewitched_item = callback
            .item_on_target
            .as_ref()
            .filter(|item| {
                callback.quest == super::bewitched::QUEST
                    && super::bewitched::contribution(&callback.key)
                    && item.selected_instance
                    && item.alternatives.is_empty()
            })
            .map(|item| &item.item);
        let selector = serde_json::to_vec(&(
            callback.trigger,
            bewitched_item,
            &callback.selector,
            super::children_puzzle::binding(&callback.key)
                .or_else(|| super::column_puzzle::BOARD.binding(&callback.key))
                .map(|(_, solved)| solved),
            callback
                .effects
                .direct_use_area
                .and_then(|_| callback.item_on_target.as_ref().map(|tool| &tool.item)),
        ))
        .map_err(|error| error.to_string())?;
        let peers = selectors.entry(selector).or_default();
        let rival = if peers.len() >= MAX_SELECTOR_PEERS {
            peers.first()
        } else {
            peers.iter().find(|&&peer| !answer_apart(peer, callback))
        };
        if let Some(rival) = rival {
            return Err(format!(
                "callback {} and {}: duplicate callback selector across registries",
                rival.key, callback.key
            ));
        }
        peers.push(callback);
    }
    Ok(())
}

pub(super) fn parse(text: &str) -> Result<Vec<Callback>, String> {
    parse_with_provenance(text, false)
}

fn vengoth_entrance(key: &str) -> Option<(Position, u16, u16)> {
    let index = FACTS
        .vengoth_entries
        .iter()
        .position(|entry| *entry == key)?;
    Some((
        FACTS.vengoth_positions[index],
        FACTS.vengoth_appearances[index],
        FACTS.vengoth_lines[index],
    ))
}

fn validate_feaster_vengoth(callback: &Callback) -> Result<(), String> {
    let Some((position, appearance, line)) = vengoth_entrance(&callback.key) else {
        return Ok(());
    };
    // Compare the entire typed record so added predicates, effects, and state fail closed.
    let expected = serde_json::from_value::<Callback>(serde_json::json!({
        "key": callback.key,
        "quest": FACTS.feaster_quest,
        "trigger": "step_in",
        "actor_kind": "player",
        "selector": {"position": position, "appearance": appearance},
        "lever": null,
        "reversible": false,
        "passages": [],
        "teleport": FACTS.vengoth_destination,
        "storage": [],
        "minimum_level": FACTS.vengoth_level,
        "offerings": [],
        "return_on_failure": true,
        "sources": [
            format!("crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/feaster_of_souls/actions_entrances.lua:{line}"),
            "https://www.tibiawiki.com.br/index.php?title=Feaster_of_Souls_Quest&oldid=421868"
        ]
    }));
    if expected.is_ok_and(|expected| expected == *callback) {
        Ok(())
    } else {
        Err(format!("invalid callback {}", callback.key))
    }
}

fn parse_with_provenance(text: &str, authored: bool) -> Result<Vec<Callback>, String> {
    let document: Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if document.provenance.is_some() {
        return Err("callback provenance outside an entry document".into());
    }
    validate_document(text, document, authored)
}

fn parse_entry(text: &str) -> Result<Vec<Callback>, String> {
    let document: Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let authored = matches!(document.provenance, Some(Provenance::Authored));
    validate_document(text, document, authored)
}

fn validate_document(
    text: &str,
    mut document: Document,
    authored: bool,
) -> Result<Vec<Callback>, String> {
    if text == cradle::SOURCE {
        cradle::expand(document.callbacks.first_mut().ok_or("Cradle lever")?)?;
    }
    if document.schema != 1 || document.callbacks.len() > MAX_CALLBACKS {
        return Err("callback bounds".into());
    }
    let mut keys = BTreeSet::new();
    for callback in &document.callbacks {
        validate_feaster_vengoth(callback)?;
        let selector = &callback.selector;
        let valid_pos = |p: Position| (-15..=0).contains(&p.floor);
        let unique_offerings: BTreeSet<_> = callback.offerings.iter().map(|o| o.position).collect();
        let unique_materials: BTreeSet<_> = callback
            .offerings
            .iter()
            .map(|o| (o.position, o.item.as_str()))
            .collect();
        let paid_workbench = callback
            .effects
            .item_reward_cycle
            .as_deref()
            .is_some_and(|track| callback.craft_reward_epoch(track));
        let passage_positions: BTreeSet<_> = callback.passages.iter().map(|p| p.position).collect();
        let unique_passages: BTreeSet<_> = callback
            .passages
            .iter()
            .map(|p| (p.position, p.appearance))
            .collect();
        let unique_storage: BTreeSet<_> = callback.storage.iter().map(|s| &s.track).collect();
        let operation_tracks: BTreeSet<_> = callback.operations().map(|s| &s.track).collect();
        let alias_positions: BTreeSet<_> = selector.position_aliases.iter().copied().collect();
        if callback
            .effects
            .startup_transform
            .is_some_and(|rule| !rule.valid(callback))
        {
            return Err("invalid startup transform".into());
        }
        if callback
            .effects
            .direct_use_area
            .is_some_and(|[minimum, maximum]| {
                // Closed direct-survey owners: the Dangerous Depths charts, Rotem's map and
                // the Threatened Dreams panpipes and light vessels.
                let survey_tool = callback
                    .item_on_target
                    .as_ref()
                    .filter(|tool| tool.reusable && tool.selected_instance)
                    .map(|tool| tool.item.as_str());
                let gnome_chart = callback.quest == FACTS.depths_quest
                    && callback.key.starts_with(FACTS.depths_prefix)
                    && survey_tool.is_some_and(|tool| FACTS.charts.contains(&tool));
                let cartography = callback.quest == FACTS.cartography_quest
                    && callback.key.starts_with(FACTS.cartography_prefix)
                    && survey_tool == Some(FACTS.survey_tool);
                let dangerous_depths = gnome_chart
                    || cartography
                    || super::threatened_dreams::retains_panpipes(callback)
                    || super::threatened_dreams::fills_light_vessel(callback)
                    || super::callback_permits::area_tool(callback);
                callback.trigger != Trigger::Use
                    || callback.actor_kind != ActorKind::Player
                    || !callback.requires_world_admission
                    || !valid_pos(minimum)
                    || minimum.floor != maximum.floor
                    || minimum.x > maximum.x
                    || minimum.y > maximum.y
                    || minimum.x.abs_diff(maximum.x) >= 64
                    || minimum.y.abs_diff(maximum.y) >= 64
                    || !selector
                        .position
                        .is_some_and(|source| callback.admits_direct_use(source))
                    || if dangerous_depths {
                        !selector
                            .ordinal
                            .is_some_and(|ordinal| u8::try_from(ordinal).is_ok())
                    } else {
                        !callback.has_state_writes()
                            || selector.ordinal.is_none()
                            || callback.lever.is_some()
                            || callback.reversible
                            || callback.opening_only
                            || callback.teleport.is_some()
                            || !callback.passages.is_empty()
                            || !callback.offerings.is_empty()
                            || callback
                                .effects
                                .place_item
                                .is_none_or(|appearance| appearance == 0)
                            || callback.effects.weapon_destruction.is_some()
                            || callback.effects.transform.is_some()
                            || callback.effects.encounter.is_some()
                            || callback.effects.scene.is_some()
                            || callback.effects.item_cycle.is_some()
                            || callback.effects.item_presence.is_some()
                            || callback.effects.portals.is_some()
                            || callback.effects.merchant_entrance.is_some()
                            || callback.item_reward().is_some()
                            || callback.item_on_target.as_ref().is_none_or(|tool| {
                                !tool.selected_instance
                                    || tool.reusable
                                    || tool.count != 1
                                    || tool.replacement.is_some()
                                    || !tool.ingredients.is_empty()
                                    || !tool.alternatives.is_empty()
                                    || tool.target_remove
                                    || tool.target_replacement.is_some()
                            })
                    }
            })
        {
            return Err(format!("invalid direct-use placement {}", callback.key));
        }
        if callback
            .effects
            .weapon_destruction
            .as_ref()
            .is_some_and(|spawn| {
                callback.trigger != Trigger::Use
                    || callback.actor_kind != ActorKind::Player
                    || !callback.requires_world_admission
                    || !callback.has_state_writes()
                    || selector.position.is_none_or(|source| {
                        !valid_pos(spawn.position)
                            || spawn.position.floor != source.floor
                            || spawn.position.x.abs_diff(source.x) > 64
                            || spawn.position.y.abs_diff(source.y) > 64
                    })
                    || selector.ordinal.is_none()
                    || callback.lever.is_some()
                    || callback.reversible
                    || callback.teleport.is_some()
                    || !callback.passages.is_empty()
                    || callback.effects.encounter.is_some()
                    || callback.effects.scene.is_some()
                    || callback.effects.transform.is_none()
                    || !spawn.creature.starts_with("oteryn:creature.")
                    || !super::valid_quest_key(&spawn.creature)
                    || callback.item_on_target.as_ref().is_none_or(|tool| {
                        !tool.selected_instance
                            || !tool.reusable
                            || tool.target_remove
                            || tool.target_replacement.is_some()
                    })
            })
        {
            return Err(format!("invalid weapon destruction {}", callback.key));
        }
        if (callback.trigger == Trigger::RemoveItem && (authored || !remove_item::admitted(callback)))
            || !effects::valid_ground_item_triggers(callback)
            || (callback.key.starts_with(FACTS.mound_prefix)
            && spike_mound::chances(callback).is_none())
            || callback.effects.tool_refusal.as_ref().is_some_and(|refusal| {
            !callback.item_on_target.as_ref().is_some_and(|tool| tool.selected_instance)
                || !callback.storage.iter().any(|guard| guard.track == refusal.track)
                || refusal.message.is_empty() || refusal.message.len() > 256
        }) || !completed_quests::valid(callback)
            || (callback.key == super::dreamer_fire_bug::IGNITE
                && !super::dreamer_fire_bug::callbacks().contains(callback))
            || (FACTS.feaster_entries.contains(&callback.key.as_str()) && !feaster_routes::admitted(callback))
            || (matches!(callback.key.as_str(),
                super::dreamer_death_ring::RESET | super::dreamer_death_ring::JOURNEY_RESET)
                && !super::dreamer_death_ring::shared_reset(callback))
            || (callback.key == super::dreamer_carrot::KEY
                && !super::dreamer_carrot::shared_input(callback))
            || (callback.key == nomads_window::KEY && !nomads_window::exact(callback))
            || operation_tracks.len() != callback.operation_count()
            || !operation_tracks.is_disjoint(&unique_storage)
            || callback.storage.len() + callback.operation_count() > MAX_EFFECTS
            || callback.state_ops.iter().any(|op| !op.valid())
            || (!callback.state_ops.is_empty()
                && (callback.actor_kind != ActorKind::Player
                    || callback.reversible
                    || callback.opening_only
                    || callback.native_rule.is_some()
                    || (!callback.world_requirements.is_empty()
                        && !callback.requires_world_admission)))
            || callback.effects.success_percent.is_some_and(|percent| {
                !(1..100).contains(&percent)
                    || callback.trigger != Trigger::Use
                    || callback.actor_kind != ActorKind::Player
                    || !callback.requires_world_admission
                    || callback.reversible
                    || callback.selector.native.is_none()
                    || !callback.has_state_writes()
                    || !callback.item_on_target.as_ref().is_some_and(|tool| tool.selected_instance)
            })
            || !super::valid_quest_key(&callback.key)
            || !super::valid_quest_key(&callback.quest)
            || !keys.insert(&callback.key)
            || callback.use_range > 7
            || (callback.far_use() && callback.item_on_target.is_none())
            || (callback.use_range == 0
                && (callback.direct_native_tool_anchor().is_none()
                    || callback.effects.direct_use_area.is_some()))
            || (callback.use_range > 1
                && (callback.trigger != Trigger::Use
                    || selector.position.is_none()
                    || (callback.item_on_target.is_none()
                        && !callback.effects.encounter.as_ref().is_some_and(|encounter| {
                            callback.requires_world_admission
                                && encounter.timing.is_none()
                                && matches!(encounter.players.as_slice(), [player]
                                    if selector.position.is_some_and(|target| callback.reaches(player.from, target)))
                        }))
                    || callback.storage.is_empty()
                    || callback.is_read_only()))
            || (selector.position.is_none()
                && selector.unique.is_none()
                && selector.action.is_none()
                && selector.native.is_none()
                && selector.target_definition.is_none()
                && super::live_targets::of(&callback.key).is_none()
                && callback.effects.place_item.is_none()
                && callback.effects.carried_target_transform.is_none()
                && !callback.effects.loot_merchant
                && callback.effects.survey.is_none()
                && callback.effects.reward_draw.is_none()
                && callback.trigger != Trigger::RemoveItem)
            || selector.target_definition.as_ref().is_some_and(|definition| {
                !definition.strip_prefix("oteryn:item.tibia.i").is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()) && id.parse::<u32>().is_ok_and(|id| id > 0))
                    || callback.trigger != Trigger::Use
                    || !callback.requires_world_admission
                    || !(callback.item_on_target.as_ref().is_some_and(|item| item.selected_instance)
                        || super::make_believe::qualifies_corpse_use(callback))
                    || callback.reversible
                    || callback.opening_only
                    || callback.activation.is_some()
                    || callback.item_on_target.as_ref().is_some_and(|tool| tool.target_remove || tool.target_replacement.is_some() || !tool.ingredients.is_empty())
                    || !callback.passages.is_empty()
                    || callback.teleport.is_some()
                    || !callback.offerings.is_empty()
                    || !callback.world_requirements.is_empty()
                    || { let mut effects = callback.effects.clone(); effects.target_magic = None; !effects.is_empty() }
                    || callback.native_rule.is_some()
                    || selector.position.is_some()
                    || !selector.position_aliases.is_empty()
                    || selector.ordinal.is_some()
                    || selector.unique.is_some()
                    || selector.action.is_some()
                    || selector.appearance.is_some()
                    || selector.native.is_some()
            })
            || selector.position.is_some_and(|p| !valid_pos(p))
            || selector
                .native
                .as_ref()
                .is_some_and(|n| !valid_pos(n.position) || n.appearance == 0)
            || selector.position_aliases.len() >= MAX_SELECTOR_POSITIONS
            || alias_positions.len() != selector.position_aliases.len()
            || selector
                .position_aliases
                .iter()
                .any(|p| !valid_pos(*p) || Some(*p) == selector.position)
            || (!selector.position_aliases.is_empty()
                && (selector.position.is_none()
                    || (callback.trigger == Trigger::Use && callback.effects.random_outcome.is_none())
                    || callback.native_rule.is_some()))
            || (selector.ordinal.is_some() && selector.position.is_none())
            || (callback.trigger != Trigger::Use
                && selector.ordinal.is_some_and(|ordinal| ordinal != 0))
            || callback.teleport.is_some_and(|p| !valid_pos(p))
            || callback.failure_teleport.is_some_and(|p| {
                !valid_pos(p) || callback.trigger != Trigger::StepIn || !callback.return_on_failure
            })
            || (callback
                .world_requirements
                .iter()
                .any(|r| r.ground.is_some())
                && !callback.has_personal_state())
            || !shared_offerings::valid(callback)
            || callback.effects.combat_gate.as_ref().is_some_and(|gate| !gate.valid_for(callback))
            || callback.effects.passage_exit.as_ref().is_some_and(|exit| {
                !super::valid_quest_key(exit) || callback.lever.is_none() || !callback.reversible
                    || callback.opening_only || callback.passages.is_empty()
                    || callback.passages.iter().any(|p| !p.require_state || p.if_present)
            })
            || !effects::valid(callback)
            || !condition::valid(callback)
            || !creature_removal::valid(callback)
            || !endurance::valid(callback)
            || !harm::valid(callback)
            || !target_range::valid(callback)
            || !puzzle::valid(callback)
            || callback.effects.survey.as_ref().is_some_and(|tool| !survey::valid(callback, tool))
            || !state_operations::valid(callback)
            || callback.step_requirements.as_ref().is_some_and(|guard| !guard.valid(callback))
            || !solid_repairs::valid(callback)
            || callback
                .effects
                .teleport_effect
                .is_some_and(|effect| {
                    effect == 0
                        || effect > MAX_MAGIC_EFFECT
                        || (callback.teleport.is_none()
                            && callback.step_any().is_none()
                            && !callback.effects.return_home)
                })
            || callback.effects.failure_teleport_effect.is_some_and(|effect| {
                !(1..=MAX_MAGIC_EFFECT).contains(&effect)
                    || callback.trigger != Trigger::StepIn
                    || !callback.return_on_failure
                    || callback.teleport.is_none()
            })
            || (callback.actor_kind == ActorKind::Monster
                && (callback.selector.position.is_none()
                    || callback.trigger == Trigger::Use
                    || callback.has_state()
                    || !callback.offerings.is_empty()
                    || callback.item_on_target.is_some()
                    || callback.teleport.is_some()
                    || callback.minimum_level.is_some()
                    || callback.requires_premium
                    || callback.experience.is_some()
                    || callback.monk_reward.is_some()
                    || callback.native_rule.is_some()
                    || callback.item_reward().is_some()
                    || callback.effects.outfit_reward.is_some()
                    || callback.effects.mount_reward.is_some()
                    || callback.effects.encounter.is_some()
                    || callback.effects.portals.is_some()
                    || callback.effects.item_cycle.is_some()
                    || !callback.passages.is_empty()))
            || ((callback.requires_world_admission
                || callback.opening_only
                || callback
                    .world_requirements
                    .iter()
                    .any(|r| r.ground.is_some()))
                && ((!callback.has_state_writes()
                    && callback.effects.shared_ritual.is_none()
                    && super::world_contributions::pump_coal(callback).is_none()
                    && callback.shared_encounter_offering().is_none()
                    && callback.effects.reward_draw.is_none()
                    && !callback.has_fenced_scene())
                    || callback.native_rule.is_some())
                && !match callback.native_rule {
                    Some(NativeRule::CitadelCrystals { interaction }) => interaction.accepts(callback),
                    Some(NativeRule::MakeBelieveGong { interaction }) => interaction.accepts(callback),
                    _ => false,
                })
            || (!callback.effects.ground_outputs.is_empty() && !per_use_reward::ground_outputs_admitted(callback))
            || (callback.opening_only
                && (callback.trigger != Trigger::Use
                    || callback.lever.is_none()
                    || !callback.reversible
                    || !callback.has_state()
                    || (callback.offerings.is_empty()
                        && callback.effects.ground_outputs.is_empty()
                        && callback.effects.paired_transform.is_none()
                        && !callback.effects.party_transfer.as_ref().is_some_and(|party| party.carried_admission.is_some()))
                    || callback.experience.is_some()
                    || callback.monk_reward.is_some()
                    || callback.item_on_target.is_some()
                    || callback.native_rule.is_some()
                    || callback.item_reward().is_some()
                    || callback.effects.outfit_reward.is_some()
                    || callback.effects.mount_reward.is_some()
                    || (callback.teleport.is_some() && callback.effects.paired_transform.is_none())
                    || callback.effects.encounter.is_some()))
            || (callback.requires_premium && !callback.requires_durable_commit())
            || (callback.has_ground_stack_requirements()
                && callback.has_personal_state()
                && !callback.supports_ground_stack_guard())
            || (callback.world_requirements.len() > MAX_EFFECTS
                && !dense_ground::admitted(callback)
                && !super::dreamer_puzzles::token_requirements(callback))
            || callback.world_requirements.iter().any(|r| {
                !r.valid()
                    || (r.ground.is_none()
                        && r.appearance == 0
                        && !(r.ground_stack.is_some()
                            && ((callback.has_personal_state()
                                && callback.requires_world_admission
                                && (callback.trigger != Trigger::Use
                                        || callback.effects.scene.as_ref().is_some_and(|scene| scene.ground_conversion)))
                                || nomads_window::exact(callback))))
                    || r.ground_stack.as_ref().is_some_and(|stack| {
                        callback.actor_kind != ActorKind::Player || !ground_stack::valid(stack)
                    })
            })
            || (!callback.world_requirements.is_empty()
                && ((callback.has_personal_state() && !callback.requires_world_admission
                    && !(callback.is_read_only() && scene::machine::ride(callback)))
                    || ((!callback.offerings.is_empty() || callback.item_on_target.is_some())
                        && !callback.requires_world_admission)
                    || (callback.minimum_level.is_some()
                        && !native_trials::level_guard_admitted(callback))
                    || callback.requires_premium
                    || callback.premium_required
                    || callback.experience.is_some()
                    || callback.monk_reward.is_some()
                    || callback.native_rule.is_some()
                    || (callback.effects.item_reward.is_some()
                        && !per_use_reward::admitted(callback))
                    || callback.effects.outfit_reward.is_some()
                    || callback.effects.mount_reward.is_some()))
            || !effects::valid(callback)
            || !condition::valid(callback)
            || !creature_removal::valid(callback)
            || !puzzle::valid(callback)
            || callback
                .facing
                .is_some_and(|facing| facing > 3 || callback.teleport.is_none())
            || callback.effects.len() > MAX_EFFECTS
            || callback
                .effects
                .iter()
                .any(|e| !valid_pos(e.position) || e.effect == 0)
            || callback
                .disguise
                .as_ref()
                .is_some_and(|rule| !rule.valid_for(callback))
            || callback.effects.native_teleport_from.is_some_and(|from| {
                !valid_pos(from)
                    || !(callback.is_read_only() && callback.teleport.is_some_and(|to| to != from)
                        || callback.effects.encounter.as_ref().is_some_and(|room| {
                            room.visit_timeout.is_some() && room.players.len() == 1
                                && room.players[0].to != from && callback.teleport.is_none()
                        }))
                    || callback.trigger != Trigger::StepIn
                    || callback.selector.native.is_none()
                    || !callback.return_on_failure
            })
            || callback.head_equipment().is_some_and(|head| {
                !callback.is_read_only()
                    || callback.admission.as_ref().is_some_and(|a| a.regular_blessings || a.promotion || a.premium)
                    || callback.trigger != Trigger::StepIn
                    || callback.actor_kind != ActorKind::Player
                    || head.items.is_empty()
                    || head.items.len() > 8
                    || head.items.iter().collect::<std::collections::BTreeSet<_>>().len() != head.items.len()
                    || head.items.iter().any(|item| {
                        !item.starts_with("oteryn:item.") || !super::valid_quest_key(item)
                    })
                    || head.failure_message.is_empty()
                    || head.failure_message.len() > 256
                    || head.failure_message.contains(['\n', '\r', '\0'])
            })
            || callback.remote_teleport.as_ref().is_some_and(|remote| {
                !callback.is_read_only()
                    || !matches!(callback.trigger, Trigger::StepIn | Trigger::Use)
                    || (callback.trigger == Trigger::Use && callback.selector.position.is_none())
                    || remote.alternatives.len() >= MAX_EFFECTS
                    || std::iter::once((remote.position, remote.appearance, remote.destination, &remote.all))
                        .chain(remote.alternatives.iter().map(|route| {
                            (route.position, route.appearance, route.destination, &route.all)
                        }))
                        .any(|(position, appearance, destination, all)| {
                            appearance == 0 || !valid_pos(position) || !valid_pos(destination)
                                || all.len() >= MAX_EFFECTS || all.iter().any(|requirement| {
                                    !requirement.is_map() || requirement.appearance == 0
                                        || !valid_pos(requirement.position)
                                })
                        })
            })
            || unique_materials.len() != callback.offerings.len()
            || (unique_offerings.len() != callback.offerings.len() && !paid_workbench)
            || unique_passages.len() != callback.passages.len()
            || (callback.effects.passages_reset_after_ms.is_none()
                && passage_positions.len() != callback.passages.len())
            || callback
                .passages
                .iter()
                .any(|p| p.if_present && callback.effects.passages_reset_after_ms.is_none() && !callback.resets_guarded_exit())
            || unique_storage.len() != callback.storage.len()
            || callback.storage.iter().filter(|s| s.add.is_some()).count() > 1
            || callback.storage.iter().any(|s| {
                s.add.is_some_and(|add| {
                    add != 1
                        || s.minimum < 0
                        || s.maximum >= 10_000
                        || s.maximum.checked_add(add) != Some(s.set)
                        || s.preserve
                        || s.read_only
                        || callback.native_rule.is_some()
                        || callback.trigger != Trigger::Use
                        || callback.reversible
                        || !callback.activation.as_ref().is_some_and(|a| {
                            a.track == s.track && a.minimum == s.minimum && a.maximum == s.maximum
                        })
                })
            })
            || ((callback.has_equipped_head_requirement()
                || callback.legacy_phantom_army_passage()
                || callback.storage.iter().any(|storage| storage.read_only))
                && (!callback.is_read_only()
                    || (callback.teleport.is_none()
                        && !callback.effects.force_failure_teleport
                        && !(callback.trigger == Trigger::StepIn && callback.selector.native.is_some())
                        && (callback.trigger != Trigger::Use || callback.remote_teleport.is_none())
                        && !matches!(callback.effects.shared_trial, Some(SharedTrial::Entry { .. }))
                        && !(callback.trigger == Trigger::Use
                            && super::threatened_dreams::repeats_fairy_release(callback))
                        && !(callback.trigger == Trigger::Use
                            && callback.effects.is_empty()
                            && callback.success_message.is_some()
                            && FACTS.empty_tools.contains(&callback.key.as_str())))
                    || (callback.trigger == Trigger::StepIn && !callback.return_on_failure)
                    || callback.lever.is_some()
                    || !callback.passages.is_empty()
                    || !callback.offerings.is_empty()
                    || callback.item_on_target.is_some()
                    || callback.minimum_level.is_some()
                    || callback.requires_live_premium()
                    || callback.experience.is_some()
                    || callback.monk_reward.is_some()
                    || callback.native_rule.is_some()
                    || callback.effects.outfit_reward.is_some()
                    || callback.item_reward.is_some()
                    || callback.requirements.is_some()
                    || callback.completes
                    || callback.storage.iter().any(|storage| storage.preserve || storage.increment || storage.at_least)))
            || (callback.completes
                && (!callback.has_state() || callback.is_read_only()
                    || (callback.operation_count() == 0 && !super::lightbearer::annual_reward(callback) && callback.storage.iter().all(|s| {
                        s.preserve || s.read_only || (s.minimum..=s.maximum).contains(&s.set)
                    }))))
            || callback.activation.as_ref().is_some_and(|a| {
                callback.trigger != Trigger::Use
                    || callback.is_read_only()
                    || a.minimum > a.maximum
                    || !callback.storage.iter().any(|s| {
                        s.track == a.track
                            && s.minimum == a.minimum
                            && s.maximum == a.maximum
                            && !s.preserve
                            && !s.read_only
                    })
            })
            || callback.requirements.as_ref().is_some_and(|r| !r.valid())
            || !rewards::valid(callback)
            || callback.item_reward.as_ref().is_some_and(|reward| {
                !reward.valid()
                    || callback.trigger != Trigger::Use
                    || callback.storage.is_empty()
                    || callback.native_rule.is_some()
                    || callback.monk_reward.is_some()
                    || (callback.effects.outfit_reward.is_some() && !callback.reward_bundle)
                    || callback.reversible
                    || callback.storage.iter().all(|s| {
                        s.preserve || s.read_only || (s.minimum..=s.maximum).contains(&s.set)
                    })
            })
            || callback
                .effects
                .outfit_reward
                .as_ref()
                .is_some_and(|reward| {
                    callback.trigger != Trigger::Use
                        || callback.storage.is_empty()
                        || callback
                            .storage
                            .iter()
                            .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set))
                        || reward.addons > 3
                        || !reward
                            .outfit
                            .strip_prefix("oteryn:outfit.")
                            .is_some_and(|tail| {
                                !tail.is_empty()
                                    && tail.len() <= 146
                                    && tail.bytes().all(|b| {
                                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
                                    })
                            })
                })
            || callback.passages.len() > MAX_EFFECTS
            || callback.passages.iter().any(|p| {
                p.create_on_close.is_some_and(|id| {
                    id == 0
                        || id == p.appearance
                        || p.replacement.is_some()
                        || callback.passages.len() != 1
                        || callback.lever.is_none()
                        || !callback.reversible
                        || callback.has_state()
                        || callback.teleport.is_some()
                        || callback.item_on_target.is_some()
                        || !callback.offerings.is_empty()
                        || !callback.effects.is_empty()
                        || callback.experience.is_some()
                        || callback.monk_reward.is_some()
                        || callback.success_message.is_some()
                })
            })
            || !counter_initials::valid(callback)
            || callback.storage.len() + callback.operation_count() > MAX_EFFECTS
            || callback
                .minimum_level
                .is_some_and(|level| level == 0 || (!callback.has_personal_state()
                    && callback.level_only_step().is_none()
                    && !(FACTS.forest_gates.contains(&callback.key.as_str())
                        && callback.trigger == Trigger::StepIn && callback.teleport.is_some() && callback.return_on_failure)))
            || callback.admission.as_ref().is_some_and(|a| {
                (!a.regular_blessings && !a.promotion && !a.premium && a.head_equipment.is_none())
                    || callback.actor_kind != ActorKind::Player
                    || !callback.has_personal_state()
                    || (callback.reversible && !callback.chayenne_timed_lever())
                    || callback.opening_only
            })
            || callback
                .character_requirements
                .as_ref()
                .is_some_and(|requirements| !requirements.admits(callback) || (requirements.diving_helmet && !character_requirements::marapur_dive(callback)))
            || (callback.opens_quest_door()
                && (selector.position.is_none()
                    || selector.action.is_none()
                    || selector.ordinal.is_none()
                    || selector.appearance.is_none()
                    || callback.teleport != selector.position
                    || *callback.effects != CallbackEffects {
                        transform: callback.effects.transform,
                        ..Default::default()
                    }))
            || callback.present.len() > MAX_EFFECTS
            || callback
                .present
                .iter()
                .map(|item| &item.item)
                .collect::<BTreeSet<_>>()
                .len()
                != callback.present.len()
            || callback.present.iter().any(|item| {
                !item.item.starts_with("oteryn:item.")
                    || !super::valid_quest_key(&item.item)
                    || !(1..=100).contains(&item.count)
            })
            || callback.required_travel.len() > 4
            || callback
                .required_travel
                .iter()
                .map(|requirement| &requirement.route)
                .collect::<BTreeSet<_>>()
                .len()
                != callback.required_travel.len()
            || callback.required_travel.iter().any(|requirement| {
                let route = &requirement.route;
                !route.starts_with("oteryn:service.travel.")
                    || !super::valid_quest_key(route)
                    || !route.contains('/')
                    || route.len() > 192
                    || requirement.after_transition.as_ref().is_some_and(|key| {
                        !key.starts_with("oteryn:quest-callback/") || !super::valid_quest_key(key)
                    })
            })
            || ((!callback.present.is_empty() || !callback.required_travel.is_empty())
                && (!callback.has_state() || callback.is_read_only()))
            || (callback.offerings.len() > MAX_EFFECTS && !callback.consumes_required_stacks())
            || callback
                .experience
                .is_some_and(|xp| !(1..=super::QUESTGATE0_RL_05).contains(&xp))
            || callback.monk_reward.as_ref().is_some_and(|reward| {
                callback.quest != super::monk_shrines::QUEST
                    || callback.trigger != Trigger::Use
                    || !callback.has_state()
                    || reward.item_source_id.is_some_and(|id| {
                        !FACTS.monk_items.contains(&u64::from(id))
                    })
                    || reward.learn_spell.as_deref().is_some_and(|key| {
                        !FACTS.monk_spells.contains(&key)
                    })
            })
            || callback.effects.pour_fluid.is_some_and(|subtype| {
                !(1..=20).contains(&subtype)
                    || callback.trigger != Trigger::Use
                    || callback.selector.native.is_none()
                    || (callback.effects.target_transform.is_none() && callback.effects.next_fluid.is_none())
                    || !callback.has_personal_state()
                    || !callback.item_on_target.as_ref().is_some_and(|tool| {
                        tool.selected_instance && tool.reusable && tool.ingredients.is_empty()
                    })
            })
            || (!callback.offerings.is_empty() && !callback.has_personal_state())
            || (callback.key.starts_with(FACTS.m01b_prefix)
                && !imported_explore::admitted(callback))
            || (((callback
                .key
                .starts_with(FACTS.anniversary_prefix)
                && !callback
                    .key
                    .starts_with(FACTS.anniversary_return))
                || callback
                    .key
                    .starts_with(FACTS.time_machine_prefix)
                || callback.key == FACTS.pits_entry)
                && !character_requirements::entry_admitted(callback))
            || callback.sources.is_empty()
            || (authored
                && (!callback.key.starts_with("oteryn:quest-callback/authored-")
                    || !callback.sources.iter().any(|source| source.starts_with("oteryn-authored:"))))
            || !(imported_explore::admitted(callback)
                || treasure_source::admitted(callback)
                || feaster_routes::admitted(callback)
                || character_requirements::entry_admitted(callback)
                || asura_authored::admitted(callback)
                || callback.sources.iter().any(|source| {
                    (authored && source.starts_with("oteryn-authored:"))
                        || (source.starts_with("canonical:content/quests/definitions/")
                            && source.rsplit_once(":sha256:").is_some_and(|(_, hash)| {
                                hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                            }))
                        || source.starts_with("canary:04b83b512114bfd888000d6e1433ed8ecaec7c5b:")
                        ||
                    // Dryad Garden uses the pinned Crystal donor; the earlier callbacks use Canary.
                    (source == "oteryn-native:world-change-journal:v1"
                        && callback
                            .key
                            .starts_with(FACTS.journal_prefix)
                        && callback.requires_world_admission
                        && callback.world_change.as_ref().is_none_or(|gate| {
                            callback.key.strip_prefix(FACTS.journal_prefix)
                                .and_then(|key| key.split_once('/'))
                                .is_some_and(|(program, _)| program == gate)
                        }))
                        || super::nimmersatt::admitted_source(callback, source)
                        || phase::authored_source(callback, source)
                        || (source == super::bewitched::SOURCE
                            && callback.quest == super::bewitched::QUEST
                            && super::bewitched::contribution(&callback.key))
                        || (source == "oteryn:authored:bewitched/s4"
                            && callback.quest == FACTS.bewitched_quest
                            && callback.key
                                == FACTS.bewitched_contribution)
                        || source.starts_with("canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:")
                        || source.starts_with("crystal:201189f871d23597b82caf88fd611454a2ddefb8:")
                        || (callback.effects.outfit_reward.is_some()
                            && source
                                .starts_with("crystal:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:"))
                        || source
                            .starts_with("crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:")
                        || (callback.quest == super::kill_objectives::QUEST
                            && source == "crystal:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/startup/tables/chest.lua:2551-2580#sha256:0ca1a7ad6da9589d1b77ff847a70f306b2086464e7dce21afad53e0c852478ca")
                }))
            || callback.item_on_target.as_ref().is_some_and(|item| {
                let accepted: BTreeSet<_> = std::iter::once(item.item.as_str())
                    .chain(item.alternatives.iter().map(String::as_str))
                    .collect();
                let ingredients: BTreeSet<_> = item.ingredients.iter().map(|i| &i.item).collect();
                item.target_replacement == Some(0)
                    || (item.target_remove
                        && (item.target_replacement.is_some()
                            || callback.effects.transform.is_some()))
                    || (item.replacement.is_some() && item.count != 1)
            || (item.reusable && (item.count != 1 || item.replacement.is_some()))
                    || !callback.requires_durable_commit()
                    || if item.on_step {
                        !callback.has_personal_state()
                            || callback.trigger != Trigger::StepIn
                            || !callback.requires_world_admission
                            || callback.selector.native.is_none()
                            || item.reusable
                            || item.replacement.is_some()
                            || item.target_replacement.is_some()
                    } else {
                        callback.trigger != Trigger::Use
                            && !super::dreamer_carrot::shared_input(callback)
                    }
                    || (item.selected_instance && !callback.requires_world_admission)
                    || (item.source_fluid_subtype.is_some()
                        && (!item.selected_instance || item.count != 1
                            || item.on_step
                            || (item.source_fluid_subtype != Some(0) && item.replacement.is_some())
                            || !item.alternatives.is_empty()
                            || callback.passages.iter().any(|p| p.replacement_passable == Some(false))))
                    || item.count == 0
                    || item.count > 100
                    || item.ingredients.len() > 15
                    || ingredients.len() != item.ingredients.len()
                    || (!item.ingredients.is_empty()
                        && (item.reusable
                            || item.replacement.is_some()
                            || callback.key == super::rotten_blood::SACRIFICE))
                    || item.ingredients.iter().any(|input| {
                        input.count == 0
                            || input.count > 100
                            || !super::valid_quest_key(&input.item)
                            || accepted.contains(input.item.as_str())
                    })
                    || !super::valid_quest_key(&item.item)
                    || item.alternatives.len() > if callback.effects.pour_fluid.is_some() { 23 } else if callback.effects.weapon_destruction.is_some() || (callback.effects.transform.is_some() && item.has_weapon_alternatives()) || item.uses_destruction_weapons() { 255 } else { 3 }
                    || accepted.len() != item.alternatives.len() + 1
                    || item
                        .alternatives
                        .iter()
                        .any(|key| !super::valid_quest_key(key))
                    || item
                        .replacement
                        .as_ref()
                        .is_some_and(|key| !super::valid_quest_key(key))
            })
            || callback
                .failure_message
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.len() > 256 || s.contains(['\n', '\r', '\0']))
            || callback
                .success_message
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.len() > 1_020 || s.contains(['\n', '\r', '\0']))
            || callback
                .native_rule
                .is_some_and(|rule| !valid_native_callback(callback, rule))
            || callback
                .lever
                .is_some_and(|p| p[0] == p[1] || callback.trigger != Trigger::Use)
            || callback.passages.iter().any(|p| {
                !valid_pos(p.position)
                    || (p.require_state
                        && (callback.trigger != Trigger::Use
                            || callback.lever.is_none()
                            || !callback.reversible
                            || p.replacement.is_some()))
            })
            || callback.offerings.iter().any(|o| {
                !valid_pos(o.position)
                    || o.count == 0
                    || o.count > 100
                    || !super::valid_quest_key(&o.item)
            })
            || callback.storage.iter().any(|s| {
                !super::valid_quest_key(&s.track)
                    || s.minimum > s.maximum
                    || s.set_if.is_some_and(|value| {
                        !(s.minimum..=s.maximum).contains(&value)
                            || s.preserve || s.read_only || s.at_least || s.increment || s.add.is_some()
                            || callback.native_rule.is_some() || (callback.requires_world_admission && !scene::machine::ride(callback) && callback.effects.requires_boss_ready.is_none()) || callback.opening_only
                    })
                    || (s.at_least && (s.preserve || s.increment || callback.native_rule.is_some()))
                    || (s.increment
                        && (s.preserve
                            || callback.native_rule.is_some()
                            || (s.set <= 0 && !(s.set < 0
                                && callback.effects.paired_transform.is_some()
                                && callback.teleport.is_some()
                                && callback.opening_only
                                && s.minimum.checked_add(s.set).is_some_and(|value| value >= 0)))
                            || s.maximum.checked_add(s.set).is_none()))
            })
        {
            return Err(format!("invalid callback {}", callback.key));
        }
    }
    light_period::validate(&document)?;
    Ok(document.callbacks)
}

/// Characters who entered before the throne circuit keep their original Quest pin.
pub(super) fn retain_pits_predecessor(catalogue: &mut QuestStateCatalogue) {
    let quest = FACTS.pits_quest;
    let prefix = FACTS.pits_prefix;
    let added = FACTS.pits_added_tracks;
    let tracks: BTreeMap<_, _> = catalogue
        .tracks
        .iter()
        .filter(|(_, track)| {
            track.quest == quest
                && !track.key.starts_with(prefix)
                && !added.contains(&track.key.as_str())
        })
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    if tracks.is_empty() {
        return;
    }
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(_, transition)| {
            transition.quest == quest
                && transition
                    .effects
                    .iter()
                    .all(|effect| tracks.contains_key(&effect.track))
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    let hash = super::definition_hash(quest, &tracks, &transitions);
    let defaults = tracks
        .into_iter()
        .map(|(key, track)| (key, track.initial))
        .collect();
    catalogue
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor { hash, defaults });
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let callbacks = load()?;
    extend_callbacks(catalogue, &callbacks)
}

fn extend_callbacks(
    catalogue: QuestStateCatalogue,
    callbacks: &[Callback],
) -> Result<QuestStateCatalogue, String> {
    let inherited: BTreeSet<_> = catalogue.tracks.keys().cloned().collect();
    let mut tracks: Vec<_> = catalogue.tracks.values().cloned().collect();
    let mut transitions: Vec<_> = catalogue.transitions.values().cloned().collect();
    let published = published_markers::keys()?;
    super::ice_islands_seals::catalogue::declare(&mut tracks, callbacks)?;
    if callbacks
        .iter()
        .any(|callback| callback.native_rule == Some(NativeRule::SeaSerpentTelescope))
    {
        for (index, (key, (_, max))) in super::sea_serpent::TRACKS
            .into_iter()
            .zip(super::sea_serpent::RANGES)
            .enumerate()
        {
            let initial = if index == 0 { -1 } else { 0 };
            tracks.push(QuestTrack {
                key: key.into(),
                quest: super::sea_serpent::QUEST.into(),
                initial,
                min: initial,
                max: if index == 0 { 2 } else { max },
            });
        }
    }
    for callback in callbacks.iter().filter(|c| c.requires_durable_commit()) {
        for storage in &callback.storage {
            let maximum = if super::spike_visits::is_visit(&storage.track) {
                i64::MAX
            } else if storage.increment {
                storage
                    .maximum
                    .checked_add(storage.set)
                    .ok_or("callback increment overflow")?
            } else {
                storage.set.max(storage.maximum)
            };
            let mead = callback.native_rule == Some(NativeRule::BarbarianMead);
            if let Some(track) = tracks.iter_mut().find(|track| track.key == storage.track) {
                counter_initials::check_existing(callback, track)?;
                // Sven resets only total sips. A fresh streak retains source absence=-1.
                if mead && track.key == super::barbarian_mead::TRACKS[2] {
                    track.initial = -1;
                    track.min = -1;
                }
                if callback.native_rule.is_none()
                    && !storage.read_only
                    && (!storage.preserve || !inherited.contains(&storage.track))
                {
                    track.max = track.max.max(maximum);
                }
            } else {
                if callback.native_rule.is_some()
                    && !(mead && storage.track == super::barbarian_mead::DRAW)
                {
                    return Err(format!(
                        "native callback {} requires an existing track {}",
                        callback.key, storage.track
                    ));
                }
                let initial = if (mead && storage.track == super::barbarian_mead::DRAW)
                    || callback.craft_reward_epoch(&storage.track)
                {
                    0
                } else {
                    callback
                        .track_initials
                        .get(&storage.track)
                        .copied()
                        .unwrap_or_else(|| imported_explore::initial(callback, storage))
                };
                tracks.push(QuestTrack {
                    key: storage.track.clone(),
                    quest: callback.quest.clone(),
                    initial,
                    min: initial,
                    max: if storage.preserve || storage.read_only {
                        storage.maximum
                    } else {
                        maximum
                    },
                });
            }
        }
        state_operations::extend_tracks(callback, &mut tracks)?;
        // Pure gates must not acquire a generic transition: even ADD(0)
        // creates a Character revision, quest state and receipt. Retain the two
        // legacy passage entries for definition hashing and historical receipts.
        if callback.is_read_only() && !callback.legacy_phantom_army_passage() {
            continue;
        }
        if published_markers::needs_marker(callback, &published) {
            transitions.push(QuestTransition {
                world_change: None,
                key: published_markers::key(callback)?,
                quest: callback.quest.clone(),
                effects: vec![QuestEffect {
                    track: callback
                        .storage
                        .first()
                        .map(|s| &s.track)
                        .or_else(|| callback.operations().next().map(|s| &s.track))
                        .ok_or("missing value guard")?
                        .clone(),
                    from: QuestComparison::Any,
                    effect: QuestEffectKind::Computed,
                }],
                completes: false,
                experience: None,
            });
        }
        transitions.push(primary_transition(callback)?);
        if let Some(completion) = completion_transition(callback) {
            transitions.push(completion);
        }
    }
    QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|e| format!("{e:?}"))
}

/// Admit the exact summit-only definition for players already on the western approach.
pub(super) fn retain_tinder_box_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    const QUEST: &str = FACTS.tinder_quest;
    const CLAIM: &str = FACTS.tinder_entries[1];
    const COOLDOWN: &str = FACTS.tinder_cooldown;
    const OBEDIENCE: &str = FACTS.tinder_obedience;
    let Some(mut claim) = load()?.into_iter().find(|row| row.key == CLAIM) else {
        return Err("missing Tinder Box summit callback".into());
    };
    let current_marker = published_markers::key(&claim)?;
    claim.storage[0].maximum = FACTS.summit_maximum;
    claim.state_ops.clear();
    claim.effects.annual_window = None;
    claim.effects.item_reward_cycle = None;
    claim.failure_message = None;
    claim
        .sources
        .retain(|source| !source.starts_with("crystal:201189f871d23597b82caf88fd611454a2ddefb8:"));
    let mut transitions = catalogue.transitions.clone();
    let mut tracks = catalogue.tracks.clone();
    let mut marker = transitions
        .remove(&current_marker)
        .ok_or("missing summit marker")?;
    marker.key = published_markers::key(&claim)?;
    transitions.insert(marker.key.clone(), marker);
    transitions.retain(|key, _| !key.starts_with(FACTS.tinder_prefix));
    transitions.insert(CLAIM.into(), primary_transition(&claim)?);
    tracks.remove(COOLDOWN);
    tracks.remove(OBEDIENCE);
    let hash = super::definition_hash(QUEST, &tracks, &transitions);
    catalogue
        .predecessors
        .entry(QUEST.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

pub(super) fn value_marker_key(callback: &Callback) -> Result<String, String> {
    published_markers::key(callback)
}

pub(super) const TOWER_BROTHERHOOD_RANK: &str = FACTS.brotherhood_rank;

/// Crystal movement_tower.lua accepts either order at the floor's required rank.
pub(super) const TOWER_NIGHTMARE_RANK: &str = FACTS.nightmare_rank;

pub(super) fn tower_minimum_rank(key: &str) -> Option<i64> {
    if FACTS.lower_tower_cells.contains(&key) {
        Some(FACTS.lower_tower_rank)
    } else if FACTS.middle_tower_cells.contains(&key) {
        Some(FACTS.middle_tower_rank)
    } else {
        FACTS
            .tower_cells
            .contains(&key)
            .then_some(super::TOWER_MINIMUM_RANK)
    }
}

pub fn tower_nightmare_rank(key: &str) -> Option<&'static str> {
    tower_minimum_rank(key).map(|_| FACTS.nightmare_rank)
}

/// Exact canonical state operation used by both lowering and the mutation boundary.
pub fn primary_transition(callback: &Callback) -> Result<QuestTransition, String> {
    let binding = gated_binding(callback)?;
    let bound_index = callback
        .storage
        .iter()
        .position(|state| !state.preserve)
        .or_else(|| {
            (callback.has_fenced_scene()
                && callback.operation_count() == 0
                && !callback.storage.is_empty())
            .then_some(0)
        });
    let mut effects: Vec<_> = callback
        .storage
        .iter()
        .enumerate()
        .map(|(index, state)| QuestEffect {
            track: state.track.clone(),
            from: QuestComparison::Between(state.minimum, state.maximum),
            effect: match callback.native_rule {
                Some(rule) => QuestEffectKind::Native(rule),
                None if state.set_if.is_some() => QuestEffectKind::SetIf {
                    equals: state.set_if.unwrap_or(state.minimum),
                    value: state.set,
                },
                None if state.add.is_some() => QuestEffectKind::Add(state.add.unwrap_or(0)),
                None if state.preserve => match binding.filter(|_| Some(index) == bound_index) {
                    Some(binding) => QuestEffectKind::AddWithBinding { delta: 0, binding },
                    None => QuestEffectKind::Add(0),
                },
                None if state.at_least => match binding.filter(|_| Some(index) == bound_index) {
                    Some(binding) => QuestEffectKind::RaiseToWithBinding {
                        value: state.set,
                        binding,
                    },
                    None => QuestEffectKind::RaiseTo(state.set),
                },
                None if state.increment => match binding.filter(|_| Some(index) == bound_index) {
                    Some(binding) => QuestEffectKind::AddWithBinding {
                        delta: state.set,
                        binding,
                    },
                    None => QuestEffectKind::Add(state.set),
                },
                None => match binding.filter(|_| Some(index) == bound_index) {
                    Some(binding) => QuestEffectKind::SetWithBinding {
                        value: state.set,
                        binding,
                    },
                    None => QuestEffectKind::Set(state.set),
                },
            },
        })
        .collect();
    counter_journal::lower(callback, &mut effects)?;
    state_operations::append_effects(
        callback,
        binding.filter(|_| bound_index.is_none()),
        &mut effects,
    );
    super::progress_thresholds::bind(&mut effects);
    Ok(QuestTransition {
        world_change: callback.world_change.clone(),
        key: callback.key.clone(),
        quest: callback.quest.clone(),
        effects,
        completes: callback.completes
            || callback.effects.completes_quest
            || callback
                .effects
                .quest_completion
                .as_ref()
                .is_some_and(|completion| completion.claimed_rewards().is_some())
            || super::world_change_journals::completes(&callback.key),
        experience: callback.experience,
    })
}

/// New physical bindings omit display/citation fields and leave every legacy hash unchanged.
pub fn gated_binding(callback: &Callback) -> Result<Option<[u8; 32]>, String> {
    let minigame = event_minigames::policy(callback)?;
    // Mutable custody evidence always belongs to the physical writer, even
    // when an author omitted the optional flag. Keep legacy map-only hashes.
    if callback.admission.is_none()
        && !callback.requires_world_admission
        && !callback.opening_only
        && callback
            .world_requirements
            .iter()
            .all(WorldRequirement::is_map)
    {
        return Ok(None);
    }
    use sha2::{Digest, Sha256};
    let mut value = serde_json::to_value(callback).map_err(|error| error.to_string())?;
    let fields = value.as_object_mut().ok_or("world callback object")?;
    if callback.key.starts_with(FACTS.journal_prefix) {
        fields.insert(
            "journal_premium".into(),
            super::world_change_journals::requires_premium(&callback.key).into(),
        );
        fields.insert(
            "journal_completes".into(),
            super::world_change_journals::completes(&callback.key).into(),
        );
    }
    if let Some(policy) = minigame {
        fields.insert(
            "event_minigame".into(),
            serde_json::to_value(policy).map_err(|error| error.to_string())?,
        );
    }
    if let Some(policy) = super::world_change_journals::policy_binding(&callback.key)? {
        fields.insert("journal_policy".into(), policy);
    }
    if let Some(minimum) = tower_minimum_rank(&callback.key) {
        fields.insert(
            "tower_nightmare_rank".into(),
            serde_json::json!([FACTS.nightmare_rank, minimum]),
        );
    }
    fields.remove("sources");
    fields.remove("success_message");
    fields.remove("failure_message");
    if let Some(effects) = fields
        .get_mut("effects")
        .and_then(serde_json::Value::as_object_mut)
    {
        effects.remove("tool_refusal");
        if let Some(encounter) = effects
            .get_mut("encounter")
            .and_then(serde_json::Value::as_object_mut)
        {
            encounter.remove("busy");
        }
    }
    let bytes = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
    Ok(Some(Sha256::digest(bytes).into()))
}

#[cfg(test)]
mod ground_item_trigger_tests;
#[cfg(test)]
mod ground_requirement_tests;

#[cfg(test)]
mod timed_tests;
#[cfg(test)]
mod travel_rows_tests;

mod reward_draw;
mod rewards;
pub mod route_achievement;

#[cfg(test)]
mod clock_tests;
#[cfg(test)]
mod craft_epoch_tests;

#[cfg(test)]
mod literal_text_tests;

#[cfg(test)]
mod ground_stack_tests;

#[cfg(test)]
mod cycle_tests;

#[cfg(test)]
mod batch4_tests;
#[cfg(test)]
mod bounded_tests;
#[cfg(test)]
mod outfit_tests;
#[cfg(test)]
mod qc_lizard_sanctuary_tests;
#[cfg(test)]
mod qc_twenty_miles_tests;

#[cfg(test)]
mod scene_tests;
#[cfg(test)]
mod shared_event_tests;

#[cfg(test)]
include!("world_callbacks_tests.rs");

#[cfg(test)]
mod tool_tests;

#[cfg(test)]
#[path = "world_callbacks/cq07_source_tests.rs"]
mod cq07_source_tests;

#[cfg(test)]
#[path = "world_callbacks/phase_tests.rs"]
mod phase_tests;

#[cfg(test)]
#[path = "world_callbacks/readable_text_tests.rs"]
mod readable_text_tests;

#[cfg(test)]
#[path = "world_callbacks/source_outfit_tests.rs"]
mod source_outfit_tests;

/// A child completion is usable only as a participant of its native primary callback.
/// The durable owner refuses direct requests for this synthetic transition.
pub fn completion_transition(callback: &Callback) -> Option<QuestTransition> {
    use sha2::{Digest, Sha256};
    let quest = callback.effects.quest_completion.as_ref()?.child_quest()?;
    // Preserve the published parent definition while the child pins the exact
    // native selector, reward and prerequisites. Human citations are not authority.
    let mut value = serde_json::to_value(callback).ok()?;
    let fields = value.as_object_mut()?;
    for field in ["sources", "success_message", "failure_message"] {
        fields.remove(field);
    }
    let binding: String = Sha256::digest(serde_json::to_vec(&value).ok()?)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(QuestTransition {
        world_change: None,
        key: format!("oteryn:quest-completion/{binding}"),
        quest: quest.to_owned(),
        effects: Vec::new(),
        completes: true,
        experience: None,
    })
}

#[cfg(test)]
mod completion_tests;

#[cfg(test)]
mod m07_trials_tests;
