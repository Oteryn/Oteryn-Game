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

mod wave;
mod witness;
pub use wave::Wave;

pub(super) const INQUISITION_WARDS: &str =
    include_str!("../../../../../content/quests/world-callbacks/inquisition-wards.json");

pub const EMBEDDED: &str = include_str!("../../../../../content/quests/world-callbacks.json");
// Each source document retains its closed admission bound.
pub const MAX_CALLBACKS: usize = 512;
/// Completes the authored Braindeath quest at the coffin whose bag the Beregar chest owns.
pub const BRAINDEATH_COFFIN: &str = "oteryn:quest-callback/authored-braindeath-coffin";
// The published world, native, and restored Twenty Miles cohorts share a boot bound.
// Standalone source documents retain the 512-callback bound above.
// Eight documents' worth: the authored quest rows outgrew the five- and six-document bounds.
pub(crate) const MAX_RUNTIME_CALLBACKS: usize = 8 * MAX_CALLBACKS;
const MAX_COFFIN_RECOVERY_VARIANTS: usize = 2;
pub(super) const MAX_EMBEDDED_CALLBACKS: usize =
    MAX_RUNTIME_CALLBACKS + MAX_COFFIN_RECOVERY_VARIANTS + spike_mound::MAX_PUBLISHED;
pub const MAX_EFFECTS: usize = 8;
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
mod arbaziloth;
mod asura_authored;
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
pub use corpse_transform::{CorpseOutcome, CorpseOutcomeEffect, CorpseTransform};
mod counterparts;
pub mod court_warlock;
pub mod cradle;
mod craft_epoch;
mod creature_removal;
pub use creature_removal::CreatureRemoval;
mod dense_ground;
mod dense_step_teleport;
mod effects;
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
pub use harm::{ChanceBand, Harm, HarmElement, PlayerVitals};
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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
            || tool.count != 1
            || tool.item != "oteryn:item.tibia.i5908"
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

    /// Crystal's return use changes only the switch; its opening timers keep running.
    pub fn chayenne_timed_lever(&self) -> bool {
        self.key == "oteryn:quest-callback/m07/realm-trial"
            && self.quest == "oteryn:quest.chayenne_realm"
            && self.selector.action == Some(55021)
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

const ORDINARY_COFFIN: &str = "oteryn:quest-callback/inquisition-vampire-hunt-coffin";
const ORDINARY_COFFIN_SIDE: &str = "oteryn:quest-callback/inquisition-vampire-hunt-coffin-side";
const WEAKENED_COFFIN: &str = "oteryn:quest-callback/inquisition-weakened-coffin";
const WEAKENED_COFFIN_SIDE: &str = "oteryn:quest-callback/inquisition-weakened-coffin-side";

pub const VAMPIRE_COFFIN_QUESTLINE: &str =
    "oteryn:quest-progress/quest/u8_2/the_inquisition_quest/questline";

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

    /// A reusable selected tool can act directly at its exact native teleport anchor.
    #[must_use]
    pub fn direct_native_tool_anchor(&self) -> Option<&NativeSelector> {
        self.selector.native.as_ref().filter(|_| {
            self.use_range == 0
                && self.trigger == Trigger::Use
                && self.actor_kind == ActorKind::Player
                && self.requires_world_admission
                && self.teleport.is_some()
                && self
                    .item_on_target
                    .as_ref()
                    .is_some_and(|tool| tool.selected_instance && tool.reusable)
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

    /// Uses the same-floor Chebyshev rule; legacy callbacks retain one-cell reach.
    #[must_use]
    pub fn reaches(&self, actor: Position, target: Position) -> bool {
        (self.fixed_horn_target() && self.selector.position == Some(target))
            || actor.floor == target.floor
                && actor.x.abs_diff(target.x) <= u16::from(self.use_range)
                && actor.y.abs_diff(target.y) <= u16::from(self.use_range)
    }

    pub fn fixed_horn_target(&self) -> bool {
        matches!(
            self.key.as_str(),
            "oteryn:quest-callback/barbarian-test/fill-horn"
                | "oteryn:quest-callback/barbarian-test/stun-bear"
        )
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
        matches!(
            self.key.as_str(),
            "oteryn:quest-callback/children-of-the-revolution-battle-passage-1"
                | "oteryn:quest-callback/children-of-the-revolution-battle-passage-2"
        ) && self.quest == "oteryn:quest.children_of_the_revolution_quest"
            && self.trigger == Trigger::StepIn
            && matches!(self.storage.as_slice(), [storage]
                if storage.track == "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/teleport_access"
                    && (storage.minimum, storage.maximum, storage.set) == (1, 1, 1)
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
    callback.quest == "oteryn:quest.the_secret_library_quest"
        && callback
            .key
            .starts_with("oteryn:quest-callback/secret-library/")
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
        return Some(("hive_born", None));
    }
    match key {
        "oteryn:quest-callback/authored-tinder-box"
        | "oteryn:quest-callback/authored-tinder-box-bones"
        | "oteryn:quest-callback/tinder-box-summit-entry" => Some(("tinder_box", None)),
        "oteryn:quest-callback/last-creep-native-return"
        | "oteryn:quest-callback/last-creep-native-exit" => None,
        key if key.starts_with("oteryn:quest-callback/last-creep-native-") => {
            Some(("last_creep_standing", None))
        }
        "oteryn:quest-callback/fire-feathered-native-darkness"
        | "oteryn:quest-callback/fire-feathered-native-life"
        | "oteryn:quest-callback/fire-feathered-native-light" => {
            Some(("the_fire_feathered_serpent", Some(3)))
        }
        "oteryn:quest-callback/grimvale-full-moon-entry" => Some(("grimvale", None)),
        "oteryn:quest-callback/roshamuul-cross-traverse" => Some(("roshamuul", Some(2))),
        "oteryn:quest-callback/roshamuul-cross-wall"
        | "oteryn:quest-callback/roshamuul-upper-passage" => Some(("roshamuul", Some(3))),
        "oteryn:quest-callback/mages-tower-entry" => Some(("the_mage_s_tower", None)),
        "oteryn:quest-callback/worldchg-m31/poacher_caves/survey" => Some(("poacher_caves", None)),
        "oteryn:quest-callback/worldchg-m31/poacher_caves/observe-game" => {
            Some(("poacher_caves", Some(2)))
        }
        "oteryn:quest-callback/deeplings-native-boss-28574"
        | "oteryn:quest-callback/deeplings-native-boss-28575"
        | "oteryn:quest-callback/deeplings-native-boss-28576"
        | "oteryn:quest-callback/deeplings-boss-28574"
        | "oteryn:quest-callback/deeplings-boss-28575"
        | "oteryn:quest-callback/deeplings-boss-28576" => Some(("deeplings", Some(3))),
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
        "oteryn:quest-callback/roshamuul-handover-mortar" => Some(("roshamuul", 0)),
        "oteryn:quest-callback/roshamuul-resonance-chamber" => Some(("roshamuul", 1)),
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
        self.key == "oteryn:quest-callback/qm48/mammoth"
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
    callbacks.extend(super::shared_switches::callbacks());
    callbacks.extend(parse_with_provenance(
        include_str!("../../../../../content/quests/authored-world-callbacks.json"),
        true,
    )?);
    callbacks.retain(|callback| super::in_runtime_scope(&callback.quest));
    bindings::apply(&mut callbacks)?;
    let tinder_entry = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/authored-tinder-box")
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
        || effects::disjoint_operands(peer, callback)
        || separate_mounds
        || distinct_live_appearances
        || random_outcome::paired(peer, callback)
        || harm::separate_bands(peer, callback)
        || target_range::separate_targets(peer, callback)
        || phase::exclusive(peer, callback)
        || puzzle::distinct_forms(peer, callback)
        || civic_alternatives(peer, callback)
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

/// Both rows can answer one World event.
pub(super) fn shares_event(left: &Callback, right: &Callback) -> bool {
    left.trigger == right.trigger && selectors_share_event(&left.selector, &right.selector)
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
        if callback.selector.target_definition.is_some() {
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
            super::children_puzzle::binding(&callback.key).map(|(_, solved)| solved),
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

fn vengoth_entrance(key: &str) -> Option<(u16, u32, u32)> {
    match key {
        "oteryn:quest-callback/q115-feaster-zarganash-32962" => Some((32962, 977, 2)),
        "oteryn:quest-callback/q115-feaster-zarganash-32963" => Some((32963, 976, 3)),
        _ => None,
    }
}

fn validate_feaster_vengoth(callback: &Callback) -> Result<(), String> {
    let Some((x, appearance, line)) = vengoth_entrance(&callback.key) else {
        return Ok(());
    };
    // Compare the entire typed record so added predicates, effects, and state fail closed.
    let expected = serde_json::from_value::<Callback>(serde_json::json!({
        "key": callback.key,
        "quest": "oteryn:quest.feaster_of_souls_quest",
        "trigger": "step_in",
        "actor_kind": "player",
        "selector": {"position": Position { x, y: 31497, floor: -7 }, "appearance": appearance},
        "lever": null,
        "reversible": false,
        "passages": [],
        "teleport": Position { x: 33647, y: 31438, floor: -10 },
        "storage": [],
        "minimum_level": 250,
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
                let gnome_chart = callback.quest == "oteryn:quest.dangerous_depths_quest"
                    && callback
                        .key
                        .starts_with("oteryn:quest-callback/dangerous-depths-daily/")
                    && matches!(
                        survey_tool,
                        Some("oteryn:item.tibia.i27307" | "oteryn:item.tibia.i27308")
                    );
                let cartography = callback.quest == "oteryn:quest.authored.cartography_101_quest"
                    && callback
                        .key
                        .starts_with("oteryn:quest-callback/cartography-101/")
                    && survey_tool == Some("oteryn:item.tibia.i22107");
                let dangerous_depths = gnome_chart
                    || cartography
                    || super::threatened_dreams::retains_panpipes(callback)
                    || super::threatened_dreams::fills_light_vessel(callback);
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
            || (callback.key.starts_with("oteryn:quest-callback/spike/mound-")
            && spike_mound::chances(callback).is_none())
            || callback.effects.tool_refusal.as_ref().is_some_and(|refusal| {
            !callback.item_on_target.as_ref().is_some_and(|tool| tool.selected_instance)
                || !callback.storage.iter().any(|guard| guard.track == refusal.track)
                || refusal.message.is_empty() || refusal.message.len() > 256
        }) || !completed_quests::valid(callback)
            || (callback.key == super::dreamer_fire_bug::IGNITE
                && !super::dreamer_fire_bug::callbacks().contains(callback))
            || (matches!(
                callback.key.as_str(),
                "oteryn:quest-callback/questpc7-feaster-entry"
                    | "oteryn:quest-callback/questpc7-feaster-purification-entry"
            ) && !feaster_routes::admitted(callback))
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
            || callback.use_range > 2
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
                        || effect > 255
                        || (callback.teleport.is_none()
                            && callback.step_any().is_none()
                            && !callback.effects.return_home)
                })
            || callback.effects.failure_teleport_effect.is_some_and(|effect| {
                !(1..=255).contains(&effect)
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
            || (callback.opening_only
                && (callback.trigger != Trigger::Use
                    || callback.lever.is_none()
                    || !callback.reversible
                    || !callback.has_state()
                    || (callback.offerings.is_empty()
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
                && ((callback.has_personal_state() && !callback.requires_world_admission)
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
                    || !callback.is_read_only()
                    || callback.trigger != Trigger::StepIn
                    || callback.selector.native.is_none()
                    || !callback.return_on_failure
                    || callback.teleport.is_none_or(|to| to == from)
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
                .any(|p| p.if_present && callback.effects.passages_reset_after_ms.is_none())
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
                            && matches!(callback.key.as_str(),
                                "oteryn:quest-callback/dangerous-depths-daily/charting-tool-empty"
                                | "oteryn:quest-callback/dangerous-depths-daily/measurements-tool-empty")))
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
                    && !(matches!(callback.key.as_str(), "oteryn:quest-callback/galthen-forest-entry" | "oteryn:quest-callback/galthen-forest-return")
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
            || callback.offerings.len() > MAX_EFFECTS
            || callback
                .experience
                .is_some_and(|xp| !(1..=super::QUESTGATE0_RL_05).contains(&xp))
            || callback.monk_reward.as_ref().is_some_and(|reward| {
                callback.quest != super::monk_shrines::QUEST
                    || callback.trigger != Trigger::Use
                    || !callback.has_state()
                    || reward.item_source_id.is_some_and(|id| {
                        ![50267, 50271, 50269, 50273, 50274, 50272, 50268].contains(&id)
                    })
                    || reward.learn_spell.as_deref().is_some_and(|key| {
                        ![
                            "candidate:spell/mystic_repulse",
                            "candidate:spell/forceful_uppercut",
                            "candidate:spell/focus_harmony",
                        ]
                        .contains(&key)
                    })
            })
            || callback.effects.pour_fluid.is_some_and(|subtype| {
                !(1..=20).contains(&subtype)
                    || callback.trigger != Trigger::Use
                    || callback.selector.native.is_none()
                    || callback.effects.target_transform.is_none()
                    || !callback.has_personal_state()
                    || !callback.item_on_target.as_ref().is_some_and(|tool| {
                        tool.selected_instance && tool.reusable && tool.ingredients.is_empty()
                    })
            })
            || (!callback.offerings.is_empty() && !callback.has_personal_state())
            || (callback.key.starts_with("oteryn:quest-callback/m01b/")
                && !imported_explore::admitted(callback))
            || (((callback
                .key
                .starts_with("oteryn:quest-callback/qm03/anniversary")
                && !callback
                    .key
                    .starts_with("oteryn:quest-callback/qm03/anniversary-return-"))
                || callback
                    .key
                    .starts_with("oteryn:quest-callback/m03/time-machine-entry-")
                || callback.key == "oteryn:quest-callback/m03/pits-of-inferno-entry")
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
                            .starts_with("oteryn:quest-callback/worldchg-m31/")
                        && callback.requires_world_admission
                        && callback.world_change.as_ref().is_none_or(|gate| {
                            callback.key.strip_prefix("oteryn:quest-callback/worldchg-m31/")
                                .and_then(|key| key.split_once('/'))
                                .is_some_and(|(program, _)| program == gate)
                        }))
                        || super::nimmersatt::admitted_source(callback, source)
                        || phase::authored_source(callback, source)
                        || (source == super::bewitched::SOURCE
                            && callback.quest == super::bewitched::QUEST
                            && super::bewitched::contribution(&callback.key))
                        || (source == "oteryn:authored:bewitched/s4"
                            && callback.quest == "oteryn:quest.authored.bewitched"
                            && callback.key
                                == "oteryn:quest-callback/qready1-bewitched-contribution")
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
                    || item.alternatives.len() > if callback.effects.pour_fluid.is_some() { 23 } else if callback.effects.weapon_destruction.is_some() { 255 } else { 3 }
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
                .is_some_and(|s| s.is_empty() || s.len() > 256 || s.contains(['\n', '\r', '\0']))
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
                            || callback.native_rule.is_some() || callback.requires_world_admission || callback.opening_only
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
    let quest = "oteryn:quest.the_pits_of_inferno_quest";
    let prefix = "oteryn:quest-progress/crystalserver/pits-of-inferno/";
    let added = [
        "oteryn:quest-progress/chosen-source/the_pits_of_inferno_quest/s2",
        "oteryn:quest-progress/quest/u7_9/the_pits_of_inferno/shortcut_hub_door",
        "oteryn:quest-progress/quest/u7_9/the_pits_of_inferno/shortcut_lever_door",
    ];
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
    const QUEST: &str = "oteryn:quest.tinder_box_quest_chyllfroest";
    const CLAIM: &str = "oteryn:quest-callback/authored-tinder-box-bones";
    const COOLDOWN: &str = "oteryn:quest-progress/chosen/tinder-box/claimed-at";
    const OBEDIENCE: &str = "oteryn:quest-progress/chosen/tinder-box/obedience";
    let Some(mut claim) = load()?.into_iter().find(|row| row.key == CLAIM) else {
        return Err("missing Tinder Box summit callback".into());
    };
    let current_marker = published_markers::key(&claim)?;
    claim.storage[0].maximum = 1;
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
    transitions.retain(|key, _| !key.starts_with("oteryn:quest-callback/tinder-box/"));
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

pub(super) const TOWER_BROTHERHOOD_RANK: &str =
    "oteryn:quest-progress/quest/u7_9/brotherhood_outfits/outfits";

/// Crystal movement_tower.lua admits rank four from either order on these three cells.
pub fn tower_nightmare_rank(key: &str) -> Option<&'static str> {
    matches!(
        key,
        "oteryn:quest-callback/dreamer-dread-lord-tower-3054"
            | "oteryn:quest-callback/dreamer-dread-lord-tower-3055"
            | "oteryn:quest-callback/dreamer-dread-lord-tower-3056"
    )
    .then_some("oteryn:quest-progress/quest/u7_9/nightmare_outfits/outfits")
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
    state_operations::append_effects(
        callback,
        binding.filter(|_| bound_index.is_none()),
        &mut effects,
    );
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
    if callback
        .key
        .starts_with("oteryn:quest-callback/worldchg-m31/")
    {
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
    if let Some(alternate) = tower_nightmare_rank(&callback.key) {
        fields.insert(
            "tower_nightmare_rank".into(),
            serde_json::json!([alternate, 4]),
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
mod tests {
    #[test]
    fn a_malformed_world_document_is_refused() {
        assert_eq!(check(), Ok(()));
        assert!(load_callback_documents(&[("broken.json", "{")], &[]).is_err());
    }

    #[test]
    fn r4a2_world_documents_extend_the_shared_registry() -> Result<(), String> {
        let shared = load_callback_documents(&[], &[])?;
        let original = shared
            .iter()
            .find(|callback| callback.key.ends_with("/postman-folda-mailbox"))
            .ok_or("shared callback")?;
        let wire = |callback: &Callback| {
            serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string()
        };
        let mut added = original.clone();
        added.key.push_str("-test-entry");
        added.selector.action = Some(42);
        let collision = wire(&added);
        added.selector.action = original.selector.action;
        added
            .selector
            .native
            .as_mut()
            .ok_or("native selector")?
            .position
            .x = 1;
        let valid = wire(&added);
        let loaded = load_callback_documents(&[("fixture.json", &valid)], &[])?;
        assert_eq!(loaded.len(), shared.len() + 1);
        assert!(loaded.contains(&added));
        assert!(loaded.contains(original));

        // A written null is neither a donor row nor an authored one, in both document kinds.
        parse(&valid)?;
        let null = valid.replacen('{', "{\"provenance\":null,", 1);
        assert!(parse(&null).is_err());
        let error = load_callback_documents(&[("null.json", &null)], &[])
            .err()
            .ok_or("null provenance was admitted")?;
        assert!(error.starts_with("null.json"), "{error}");

        parse(&collision)?;
        let error = load_callback_documents(&[("collision.json", &collision)], &[])
            .err()
            .ok_or("duplicate placement was admitted")?;
        assert!(error.contains("conflicts with"), "{error}");
        assert!(error.starts_with("collision.json: "), "{error}");

        // Two entries on one placement: the error names both files.
        let mut second = added.clone();
        second.key.push_str("-second");
        let error = load_callback_documents(
            &[("first.json", &valid), ("second.json", &wire(&second))],
            &[],
        )
        .err()
        .ok_or("duplicate selector was admitted")?;
        assert!(error.starts_with("first.json, second.json: "), "{error}");

        let duplicate = wire(original);
        for bad in [
            "{",
            r#"{"schema":2,"callbacks":[]}"#,
            r#"{"schema":1,"callbacks":[],"extra":true}"#,
            &duplicate,
        ] {
            assert!(
                load_callback_documents(&[("bad.json", bad)], &[]).is_err(),
                "{bad}"
            );
        }
        assert!(
            load_callback_documents(&[("first.json", &valid), ("second.json", &valid)], &[])
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn tibia_tales_kit_rules_admit_the_rectangle_and_keep_distinct_receipts() -> Result<(), String>
    {
        let loaded = crate::quest::loader::load_embedded_quest_state("q115-tibia-tales")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::load_for(loaded.catalogue())?;
        let kits: Vec<_> = callbacks
            .iter()
            .filter(|row| {
                row.key
                    .starts_with("oteryn:quest-callback/tibia-tales/jack-kit-")
            })
            .collect();
        assert_eq!(kits.len(), 5);
        let mut receipts = std::collections::BTreeSet::new();
        for kit in kits {
            let [first, last] = kit.effects.direct_use_area.ok_or("room")?;
            assert!(kit.admits_direct_use(first));
            assert!(kit.admits_direct_use(last));
            assert!(!kit.admits_direct_use(super::Position {
                x: first.x - 1,
                ..first
            }));
            assert!(!kit.admits_direct_use(super::Position {
                floor: first.floor + 1,
                ..first
            }));
            let item = kit.item_on_target.as_ref().ok_or("kit tool")?;
            assert_eq!(item.count, 1);
            assert!(item.selected_instance && !item.reusable);
            let receipt = kit.storage.last().ok_or("kit receipt")?;
            assert_eq!((receipt.minimum, receipt.maximum, receipt.set), (0, 0, 1));
            assert!(receipts.insert(&receipt.track));
            assert!(loaded.catalogue().transition(&kit.key).is_some());
        }
        Ok(())
    }

    #[test]
    fn life_ring_cache_mounts_a_completing_container_claim() -> Result<(), String> {
        let callbacks = super::load()?;
        let cache = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/authored-life-ring-cache")
            .ok_or("Life Ring cache")?;
        let reward = cache.item_reward().as_ref().ok_or("cache reward")?;
        assert_eq!(reward.item, "oteryn:item.tibia.i2853");
        assert_eq!(reward.count, 1);
        assert!(reward.backpack_outputs.is_empty());
        assert_eq!(reward.contents.len(), 2);
        assert_eq!(reward.contents[0].item, "oteryn:item.tibia.i3052");
        assert_eq!(reward.contents[1].item, "oteryn:item.tibia.i3085");
        assert!(reward.contents.iter().all(|child| child.count == 1));
        assert!(super::primary_transition(cache)?.completes);
        Ok(())
    }

    #[test]
    fn liquid_black_mounts_coordinates_and_quick_access() -> Result<(), String> {
        use super::{Position, Trigger, load, primary_transition};
        let callbacks = load()?;
        for (name, x, y, floor, ordinal, appearance) in [
            ("coordinates", 33519, 31308, -8, 2, 2472),
            ("quick-access", 33478, 31312, -7, 2, 1949),
        ] {
            let key = format!("oteryn:quest-callback/authored-liquid-black-{name}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or_else(|| format!("missing {key}"))?;
            let selector = callback.selector.native.as_ref().ok_or("native selector")?;
            assert_eq!(selector.position, Position { x, y, floor });
            assert_eq!(
                (selector.ordinal, selector.appearance),
                (ordinal, appearance)
            );
            let visitor = &callback.storage[0];
            assert_eq!(visitor.track, crate::quest::liquid_black::VISITOR);
            if name == "coordinates" {
                assert_eq!(callback.trigger, Trigger::Use);
                assert_eq!((visitor.minimum, visitor.maximum, visitor.set), (1, 1, 2));
                let reward = callback.item_reward().as_ref().ok_or("coordinates")?;
                assert_eq!(reward.item, "oteryn:item.tibia.i14176");
                assert_eq!(reward.count, 1);
                assert_eq!(primary_transition(callback)?.effects.len(), 1);
            } else {
                assert_eq!(callback.trigger, Trigger::StepIn);
                assert!(callback.return_on_failure && callback.is_read_only());
                assert_eq!(callback.effects.teleport_effect, Some(11));
                assert_eq!(visitor.minimum, 4);
                let destination = (name == "quick-access").then_some(Position {
                    x: 33446,
                    y: 31288,
                    floor: -14,
                });
                assert_eq!(callback.teleport, destination);
            }
        }
        Ok(())
    }

    #[test]
    fn lion_inscriptions_mount_once_only_scroll_milestones() -> Result<(), String> {
        use super::{Position, Trigger, load, primary_transition};
        let callbacks = load()?;
        for (name, x, y, appearance) in [
            ("snake", 33095, 32244, 499),
            ("lizard", 33130, 32300, 518),
            ("scorpion", 33109, 32329, 499),
            ("hyena", 33127, 32340, 499),
        ] {
            let key = format!("oteryn:quest-callback/authored-lions-rock-inscription-{name}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or_else(|| format!("missing {key}"))?;
            assert_eq!(callback.trigger, Trigger::StepIn);
            let selector = callback.selector.native.as_ref().ok_or("native selector")?;
            assert_eq!(selector.position, Position { x, y, floor: -9 });
            assert_eq!((selector.ordinal, selector.appearance), (0, appearance));
            assert_eq!(callback.present.len(), 1);
            assert_eq!(callback.present[0].item, "oteryn:item.tibia.i21467");
            assert_eq!(callback.present[0].count, 1);
            assert!(
                callback
                    .success_message
                    .as_deref()
                    .is_some_and(|text| text.contains(name) || text.contains("hyaena"))
            );
            let transition = primary_transition(callback)?;
            assert_eq!(transition.effects.len(), 2);
            let flag = &callback.storage[0];
            assert!(flag.track.ends_with(&format!("/{name}_sign")));
            assert_eq!((flag.minimum, flag.maximum, flag.set), (0, 0, 1));
            let questline = &callback.storage[1];
            assert_eq!(questline.track, crate::quest::lions_rock::QUESTLINE);
            assert!(questline.increment);
            assert_eq!(questline.set, 1);
        }
        Ok(())
    }

    #[test]
    fn tibia_tales_spider_cult_binds_all_four_native_eggs() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("q115-tibia-tales")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::load_for(loaded.catalogue())?;
        let eggs: Vec<_> = callbacks
            .iter()
            .filter(|row| {
                row.key
                    .starts_with("oteryn:quest-callback/tibia-tales/spider-egg-")
            })
            .collect();
        assert_eq!(eggs.len(), 4);
        for egg in eggs {
            assert_eq!(egg.selector.appearance, Some(233));
            assert_eq!(egg.effects.transform, Some(234));
            let spawn = egg.effects.weapon_destruction.as_ref().ok_or("spawn")?;
            assert_eq!(spawn.creature, "oteryn:creature.giant_spider");
            assert!(egg.requires_world_admission);
            assert!(loaded.catalogue().transition(&egg.key).is_some());
        }
        Ok(())
    }

    #[test]
    fn classic_quest_readables_bind_world_use_at_the_written_items() -> Result<(), String> {
        use super::{Position, Trigger, load};

        let callbacks = load()?;
        for (key, position, appearance, phrase) in [
            (
                "oteryn:quest-callback/iron-helmet-porgol-account",
                Position {
                    x: 32769,
                    y: 32224,
                    floor: -7,
                },
                3506,
                "Porgol stole your books on necromancy",
            ),
            (
                "oteryn:quest-callback/isle-of-the-mists-book",
                Position {
                    x: 32855,
                    y: 32331,
                    floor: -7,
                },
                2838,
                "leaving the Isle of the Mists",
            ),
        ] {
            let row = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            assert_eq!(row.trigger, Trigger::Use);
            assert_eq!(row.selector.position, Some(position));
            assert_eq!(row.selector.appearance, Some(appearance));
            assert!(!row.requires_durable_commit());
            assert!(
                row.success_message
                    .as_deref()
                    .is_some_and(|text| text.contains(phrase))
            );
        }
        Ok(())
    }

    #[test]
    fn mastermind_source_caches_load_with_exact_container_allocations() -> Result<(), String> {
        let callbacks = super::load()?;
        for (suffix, position, appearance, ordinal, contents) in [
            (
                "first",
                (32216, 31168, -11),
                2473,
                1,
                vec![(7440, 1), (3031, 78)],
            ),
            (
                "second",
                (32084, 31062, -10),
                2472,
                2,
                vec![(7440, 1), (3031, 100), (3031, 23), (7159, 1), (7158, 2)],
            ),
        ] {
            let key = format!("oteryn:quest-callback/authored-mastermind-{suffix}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            let (x, y, floor) = position;
            assert_eq!(
                callback.selector.position,
                Some(super::Position { x, y, floor })
            );
            assert_eq!(callback.selector.appearance, Some(appearance));
            assert_eq!(callback.selector.ordinal, Some(ordinal));
            let reward = callback.effects.item_reward.as_ref().ok_or("source bag")?;
            assert_eq!(reward.item, "oteryn:item.tibia.i2853");
            assert_eq!(reward.count, 1);
            assert!(reward.backpack_outputs.is_empty());
            assert_eq!(reward.contents.len(), contents.len());
            for (actual, (item, count)) in reward.contents.iter().zip(contents) {
                assert_eq!(actual.item, format!("oteryn:item.tibia.i{item}"));
                assert_eq!(actual.count, count);
            }
        }
        Ok(())
    }

    #[test]
    fn kormarak_binds_the_native_body_and_coffin_room() -> Result<(), String> {
        let callbacks = super::load()?;
        let body = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-kormarak-reward")
            .ok_or("Kormarak body")?;
        assert_eq!(
            body.selector.position,
            Some(super::Position {
                x: 32552,
                y: 32200,
                floor: -11
            })
        );
        assert_eq!(body.selector.appearance, Some(4240));
        assert_eq!(body.selector.ordinal, Some(1));
        let objectives = super::super::death_objectives::load()?;
        let objective = objectives
            .iter()
            .find(|objective| objective.quest == body.quest)
            .ok_or("Kormarak death objective")?;
        assert!(objective.matches("oteryn:creature.demon_skeleton", 32552, 32198, 11));
        assert!(
            objective.guardian.is_none(),
            "the source map already spawns the creature"
        );

        Ok(())
    }

    #[test]
    fn temple_poison_route_gates_the_forcefield_room() -> Result<(), String> {
        let callbacks = super::load()?;
        let route = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-kormarak-poison-route")
            .ok_or("poison route callback")?;
        assert_eq!(route.trigger, super::Trigger::StepIn);
        assert_eq!(
            route.selector.position,
            Some(super::Position {
                x: 32497,
                y: 32216,
                floor: -12
            })
        );
        assert_eq!(route.selector.ordinal, Some(0));
        let room = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-kormarak-inner")
            .ok_or("forcefield room callback")?;
        assert!(room.storage.iter().any(|s| s.track
            == "oteryn:quest-progress/chosen/kormarak/gas-route"
            && s.minimum == 1
            && s.preserve));
        Ok(())
    }

    #[test]
    fn inukaya_sled_requires_the_native_cure_checkpoint_and_a_ham_each_way() -> Result<(), String> {
        let callbacks = super::load()?;
        for (direction, source, destination) in [
            ("east", (32367, 31058), (32407, 31067)),
            ("west", (32409, 31066), (32365, 31059)),
        ] {
            let key = format!("oteryn:quest-callback/ice-islands/inukaya-sled-{direction}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            let selector = callback.selector.native.as_ref().ok_or("native sled")?;
            assert_eq!(
                selector.position,
                super::Position {
                    x: source.0,
                    y: source.1,
                    floor: -7
                }
            );
            assert_eq!(selector.ordinal, 1);
            assert_eq!(selector.appearance, 7266);
            assert_eq!(
                callback.teleport,
                Some(super::Position {
                    x: destination.0,
                    y: destination.1,
                    floor: -7
                })
            );
            assert!(callback.return_on_failure);
            assert!(callback.requires_world_admission);
            assert!(
                callback
                    .storage
                    .iter()
                    .any(|s| s.track.ends_with("/mission06")
                        && s.minimum == 8
                        && s.maximum == 8
                        && s.preserve)
            );
            let input = callback.item_on_target.as_ref().ok_or("Ham input")?;
            assert!(input.on_step);
            assert_eq!(input.item, "oteryn:item.tibia.i3582");
            assert_eq!(input.count, 1);
        }
        Ok(())
    }

    #[test]
    fn valley_uses_the_three_placed_shrines() -> Result<(), String> {
        let callbacks = super::load()?;
        for (suffix, x, y, floor, item, progress) in [
            ("inukaya", 32463, 31092, -5, 50336, (-1, 1, 2)),
            ("muggy-plains", 33187, 31191, -6, 50337, (2, 2, 3)),
            ("kilmaresh", 33836, 31677, -4, 50338, (3, 3, 4)),
        ] {
            let key = format!("oteryn:quest-callback/authored-mystery-{suffix}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            assert_eq!(
                callback.selector.position,
                Some(super::Position { x, y, floor })
            );
            assert_eq!(callback.selector.appearance, Some(10225));
            assert_eq!(callback.selector.ordinal, Some(1));
            let [storage] = callback.storage.as_slice() else {
                return Err("expected the Valley fragment stage".into());
            };
            assert_eq!((storage.minimum, storage.maximum, storage.set), progress);
            assert_eq!(
                callback
                    .effects
                    .item_reward
                    .as_ref()
                    .ok_or("shrine reward")?
                    .item,
                format!("oteryn:item.tibia.i{item}")
            );
        }
        Ok(())
    }

    #[test]
    fn completion_is_bounded_terminal_and_requires_unique_claim_identities() -> Result<(), String> {
        let document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|error| error.to_string())?;
        let callback = document["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|row| row["key"] == "oteryn:quest-callback/elvenbane-return-after-defenders")
            .ok_or("completion")?
            .clone();
        let input = serde_json::json!({"schema":1,"callbacks":[callback]});
        let parsed = super::parse(&input.to_string())?;
        assert!(super::primary_transition(&parsed[0])?.completes);
        assert_eq!(
            parsed[0]
                .effects
                .quest_completion
                .as_ref()
                .ok_or("completion gate")?
                .claimed_rewards()
                .ok_or("current quest completion")?
                .len(),
            4
        );
        assert_eq!(
            parsed[0].storage.len(),
            8,
            "one atomic terminal phase and source counter write"
        );
        for bad in [
            serde_json::json!(["invalid"]),
            serde_json::json!(["oteryn:reward-claim.x", "oteryn:reward-claim.x"]),
            serde_json::json!(
                (0..9)
                    .map(|i| format!("oteryn:reward-claim.x{i}"))
                    .collect::<Vec<_>>()
            ),
        ] {
            let mut changed = input.clone();
            changed["callbacks"][0]["effects"]["quest_completion"]["claimed_rewards"] = bad;
            assert!(super::parse(&changed.to_string()).is_err());
        }
        let mut changed_source = input.clone();
        changed_source["callbacks"][0]["sources"][0] = serde_json::json!(
            "crystal:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/startup/tables/chest.lua:2551-2580#sha256:changed"
        );
        assert!(
            super::parse(&changed_source.to_string()).is_err(),
            "current donor citation remains exact"
        );
        let mut changed = input;
        for storage in changed["callbacks"][0]["storage"]
            .as_array_mut()
            .ok_or("storage")?
        {
            storage["preserve"] = serde_json::json!(true);
        }
        assert!(
            super::parse(&changed.to_string()).is_err(),
            "read-only storage cannot finish a quest"
        );
        Ok(())
    }

    #[test]
    fn bounded_position_aliases_share_one_step_callback() -> Result<(), String> {
        let document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|error| error.to_string())?;
        let callback = document["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|c| c["key"] == "oteryn:quest-callback/elvenbane-basement-entry")
            .ok_or("activation")?
            .clone();
        let mut input = serde_json::json!({"schema":1,"callbacks":[callback]});
        let alias = serde_json::json!({"x":32598,"y":31653,"floor":-8});
        input["callbacks"][0]["selector"]["position_aliases"] = serde_json::json!([alias.clone()]);
        assert!(
            parse(&input.to_string()).is_ok(),
            "bounded alternate source position must retain one callback identity"
        );
        for bad in 0..6 {
            let mut value = input.clone();
            match bad {
                0 => {
                    value["callbacks"][0]["selector"]["position_aliases"] =
                        serde_json::json!([alias.clone(), alias.clone()])
                }
                1 => {
                    value["callbacks"][0]["selector"]["position_aliases"] =
                        serde_json::json!([{"x":1,"y":1,"floor":1}])
                }
                2 => value["callbacks"][0]["selector"]["position"] = serde_json::Value::Null,
                3 => value["callbacks"][0]["trigger"] = "use".into(),
                4 => {
                    value["callbacks"][0]["selector"]["position_aliases"] = serde_json::Value::Array(
                        (0..MAX_SELECTOR_POSITIONS)
                            .map(|x| serde_json::json!({"x":x,"y":1,"floor":-8}))
                            .collect(),
                    )
                }
                _ => {
                    value["callbacks"][0]["selector"]["position_aliases"] =
                        serde_json::json!([value["callbacks"][0]["selector"]["position"].clone()])
                }
            }
            assert!(
                parse(&value.to_string()).is_err(),
                "invalid alias case{bad}"
            );
        }
        Ok(())
    }

    use super::*;

    #[test]
    fn qengine_shared_access_rejects_ambiguous_or_unbounded_effects() -> Result<(), String> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        parse(&source.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let index = |name: &str| {
            callbacks
                .iter()
                .position(|c| c["key"].as_str().is_some_and(|k| k.ends_with(name)))
                .ok_or(name.to_owned())
        };
        let portals = index("thais-lighthouse-portals")?;
        let encounter = index("annihilator-entry")?;
        let cycle = index("triangle-tower-lever")?;
        for case in 0..8 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][portals]["effects"]["portals"]["portals"][1]["position"] = bad
                        ["callbacks"][portals]["effects"]["portals"]["portals"][0]["position"]
                        .clone()
                }
                1 => bad["callbacks"][portals]["effects"]["portals"]["lifetime_us"] = 0.into(),
                2 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"] =
                        serde_json::json!([])
                }
                3 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"][1]["to"] =
                        bad["callbacks"][encounter]["effects"]["encounter"]["players"][0]["to"]
                            .clone()
                }
                4 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["monsters"][0]["position"]
                        ["floor"] = 1.into()
                }
                5 => bad["callbacks"][cycle]["effects"]["item_cycle"]["create"] = 0.into(),
                6 => bad["callbacks"][cycle]["effects"]["facing"] = "north".into(),
                _ => bad["callbacks"][cycle]["effects"]["unknown"] = true.into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "invalid effect case {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn conditional_storage_compiles_exact_value_effect_and_rejects_guard_overloading()
    -> Result<(), String> {
        let callback = serde_json::json!({
            "key":"oteryn:quest-callback/conditional-reset", "quest":"oteryn:quest/conditional-reset",
            "trigger":"use", "selector":{"position":{"x":1,"y":2,"floor":-7}},
            "reversible":false, "passages":[], "offerings":[], "return_on_failure":false,
            "storage":[{"track":"oteryn:quest-progress/conditional-reset/flag", "minimum":-1,"maximum":2,"set":0,"set_if":1}],
            "sources":["crystal:201189f871d23597b82caf88fd611454a2ddefb8:fixture.lua:1"]
        });
        let encoded = |callback: serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()
        };
        let callbacks = parse(&encoded(callback.clone()))?;
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
            &callbacks,
        )?;
        let effect = catalogue
            .transition("oteryn:quest-callback/conditional-reset")
            .ok_or("transition")?
            .effects[0]
            .effect;
        assert_eq!(
            effect,
            QuestEffectKind::SetIf {
                equals: 1,
                value: 0
            }
        );
        for (field, value) in [
            ("set_if", serde_json::json!(3)),
            ("read_only", serde_json::json!(true)),
            ("preserve", serde_json::json!(true)),
        ] {
            let mut invalid = callback.clone();
            invalid["storage"][0][field] = value;
            assert!(parse(&encoded(invalid)).is_err());
        }
        Ok(())
    }

    #[test]
    fn conditional_failure_destination_requires_returning_step_and_native_floor()
    -> Result<(), String> {
        let document: serde_json::Value =
            serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
        let mut callback = document["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|c| {
                c["key"]
                    .as_str()
                    .is_some_and(|k| k.ends_with("liquid-black-shortcut"))
            })
            .cloned()
            .ok_or("returning step")?;
        callback["failure_teleport"] = serde_json::json!({"x":32818,"y":31599,"floor":-9});
        let encoded = |callback: serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()
        };
        assert!(parse(&encoded(callback.clone())).is_ok());
        for (field, value) in [
            ("trigger", serde_json::json!("use")),
            ("return_on_failure", serde_json::json!(false)),
            (
                "failure_teleport",
                serde_json::json!({"x":1,"y":2,"floor":-16}),
            ),
        ] {
            let mut invalid = callback.clone();
            invalid[field] = value;
            assert!(parse(&encoded(invalid)).is_err());
        }
        Ok(())
    }

    #[test]
    fn native_counterparts_and_teleport_cues_fail_closed() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("/ancient-tombs-morguthis-entry"))
            .ok_or("native room")?;
        let wire = |c: &Callback| serde_json::json!({"schema":1,"callbacks":[c]}).to_string();
        parse(&wire(&callback))?;
        let mut invalid = callback.clone();
        invalid
            .selector
            .native
            .as_mut()
            .ok_or("native binding")?
            .position
            .floor = 1;
        assert!(parse(&wire(&invalid)).is_err());
        let mut invalid = callback.clone();
        invalid
            .selector
            .native
            .as_mut()
            .ok_or("native binding")?
            .appearance = 0;
        assert!(parse(&wire(&invalid)).is_err());
        for effect in [0, 256] {
            let mut invalid = callback.clone();
            invalid.effects.teleport_effect = Some(effect);
            assert!(parse(&wire(&invalid)).is_err());
        }
        let mut invalid = callback.clone();
        invalid.teleport = None;
        assert!(parse(&wire(&invalid)).is_err());
        let mut native_only = callback;
        native_only.selector.unique = None;
        parse(&wire(&native_only))?;
        native_only.selector.native = None;
        assert!(parse(&wire(&native_only)).is_err(), "no wildcard selector");
        let mut closed_rule = load()?
            .into_iter()
            .find(|c| c.native_rule.is_some())
            .ok_or("closed source rule")?;
        parse(&wire(&closed_rule))?;
        closed_rule.selector.native = Some(NativeSelector {
            position: Position {
                x: 7,
                y: 1,
                floor: -7,
            },
            ordinal: 0,
            appearance: 415,
        });
        assert!(
            parse(&wire(&closed_rule)).is_err(),
            "closed source rule cannot acquire an unrelated alias"
        );
        Ok(())
    }

    #[test]
    fn monster_puzzles_and_world_predicates_reject_value_participants() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("/behemoth"))
            .ok_or("template")?;
        callback.actor_kind = ActorKind::Monster;
        callback.trigger = Trigger::StepIn;
        callback.selector.position = Some(Position {
            x: 32478,
            y: 31904,
            floor: -5,
        });
        callback.selector.unique = None;
        callback.selector.action = None;
        callback.selector.appearance = Some(431);
        callback.lever = None;
        callback.reversible = false;
        callback.storage.clear();
        callback.passages.clear();
        callback.offerings.clear();
        callback.teleport = None;
        callback.effects.transform = Some(430);
        callback.effects.item_presence = Some(ItemPresence {
            position: Position {
                x: 32478,
                y: 31904,
                floor: -5,
            },
            appearance: 1948,
        });
        let wire = |c: &Callback| serde_json::json!({"schema":1,"callbacks":[c]}).to_string();
        parse(&wire(&callback))?;
        for field in [
            "storage",
            "experience",
            "teleport",
            "minimum_level",
            "item_on_target",
        ] {
            let mut value = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
            value[field] = match field {
                "storage" => {
                    serde_json::json!([{"track":"oteryn:quest-progress/fixture/test","minimum":-1,"maximum":0,"set":1}])
                }
                "experience" => 1.into(),
                "minimum_level" => 30.into(),
                "teleport" => serde_json::json!({"x":1,"y":1,"floor":-7}),
                _ => {
                    serde_json::json!({"item":"oteryn:item.tibia.i3031","count":1,"replacement":null,"target_replacement":null})
                }
            };
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[value]}).to_string()).is_err(),
                "monster accepted {field}"
            );
        }
        callback.actor_kind = ActorKind::Player;
        callback.world_requirements = vec![WorldRequirement {
            hidden: false,
            ground: None,
            position: Position {
                x: 1,
                y: 1,
                floor: -7,
            },
            appearance: 2773,
            ground_stack: None,
        }];
        parse(&wire(&callback))?;
        callback.experience = Some(1);
        assert!(parse(&wire(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn registry_accepts_only_disjoint_phases_of_one_quest() -> Result<(), String> {
        let mut phase_zero = load()?.into_iter().next().ok_or("callback")?;
        phase_zero.storage = vec![Storage {
            track: "oteryn:quest-progress/fixture/phase".into(),
            minimum: 0,
            maximum: 0,
            set: 1,
            preserve: false,
            increment: false,
            at_least: false,
            read_only: false,
            set_if: None,
            add: None,
        }];
        let mut phase_one = phase_zero.clone();
        phase_one.key.push_str("-phase-one");
        phase_one.storage[0].minimum = 1;
        phase_one.storage[0].maximum = 1;
        validate_registry(&[phase_zero.clone(), phase_one.clone()])?;
        let peers = std::slice::from_ref(&phase_zero);
        validate_entry_ownership(&phase_one, peers.iter())?;
        let mut repeated_zero = phase_zero.clone();
        repeated_zero.key.push_str("-repeated-zero");
        assert!(
            validate_registry(&[phase_zero.clone(), phase_one.clone(), repeated_zero,]).is_err()
        );
        for case in 0..5 {
            let mut invalid = phase_one.clone();
            match case {
                0 => invalid.storage[0].minimum = 0,
                1 => invalid.quest.push_str("-other"),
                2 => invalid.storage[0].at_least = true,
                3 => invalid.storage.clear(),
                _ => invalid.actor_kind = ActorKind::Monster,
            }
            assert!(validate_entry_ownership(&invalid, peers.iter()).is_err());
            assert!(validate_registry(&[phase_zero.clone(), invalid]).is_err());
        }
        phase_zero.storage[0].at_least = true;
        assert!(validate_registry(&[phase_zero, phase_one]).is_err());
        Ok(())
    }

    #[test]
    fn registry_refuses_different_keys_on_the_same_selector() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|callback| callback.key.ends_with("triangle-tower-lever"))
            .ok_or("triangle callback")?;
        let mut alias = original.clone();
        alias.key = "oteryn:quest-callback/triangle-selector-alias".into();
        let expected = format!(
            "callback {} and {}: duplicate callback selector across registries",
            original.key, alias.key
        );
        // Isolate the duplicate selector from the separate registry size bound.
        assert_eq!(validate_registry(&[original, alias]), Err(expected));
        Ok(())
    }

    #[test]
    fn effect_wire_forms_preserve_receipt_serialization_and_reject_mixing() -> Result<(), String> {
        for wire in [
            serde_json::json!([{"position": {"x": 32968, "y": 32630, "floor": -7}, "effect": 54}]),
            serde_json::json!({"transform": null, "facing": "south", "magic": null,
                "portals": null, "item_cycle": null, "encounter": null}),
        ] {
            let effects: CallbackEffectSet =
                serde_json::from_value(wire.clone()).map_err(|e| e.to_string())?;
            assert_eq!(
                serde_json::to_value(&effects).map_err(|e| e.to_string())?,
                wire
            );
        }
        let mut mixed: CallbackEffectSet = serde_json::from_value(serde_json::json!([
            {"position": {"x": 32968, "y": 32630, "floor": -7}, "effect": 54}
        ]))
        .map_err(|e| e.to_string())?;
        mixed.facing = Some(Facing::South);
        assert!(serde_json::to_value(&mixed).is_err());
        assert!(
            serde_json::from_value::<CallbackEffectSet>(serde_json::json!({"unknown": true}))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn qengine_shared_access_rejects_ambiguous_or_unbounded_effects_questpc4() -> Result<(), String>
    {
        let mut source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        let fixtures: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/quest-authoring/samples/qengine-access-test-fixtures.json"
        ))).map_err(|error| error.to_string())?;
        // The committed canonical row now owns Triangle. Supplement only missing
        // fixture keys, retaining the actual production callback under test.
        let fixture_callbacks = fixtures["callbacks"].as_array().ok_or("fixtures")?;
        let rows = source["callbacks"].as_array_mut().ok_or("callbacks")?;
        for fixture in fixture_callbacks {
            if !rows.iter().any(|row| row["key"] == fixture["key"]) {
                rows.push(fixture.clone());
            }
        }
        parse(&source.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let index = |name: &str| {
            callbacks
                .iter()
                .position(|c| c["key"].as_str().is_some_and(|k| k.ends_with(name)))
                .ok_or(name.to_owned())
        };
        let portals = index("thais-lighthouse-portals")?;
        let encounter = index("annihilator-entry")?;
        let cycle = index("triangle-tower-lever")?;
        for case in 0..8 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][portals]["effects"]["portals"]["portals"][1]["position"] = bad
                        ["callbacks"][portals]["effects"]["portals"]["portals"][0]["position"]
                        .clone()
                }
                1 => bad["callbacks"][portals]["effects"]["portals"]["lifetime_us"] = 0.into(),
                2 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"] =
                        serde_json::json!([])
                }
                3 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"][1]["to"] =
                        bad["callbacks"][encounter]["effects"]["encounter"]["players"][0]["to"]
                            .clone()
                }
                4 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["monsters"][0]["position"]
                        ["floor"] = 1.into()
                }
                5 => bad["callbacks"][cycle]["effects"]["item_cycle"]["create"] = 0.into(),
                6 => bad["callbacks"][cycle]["effects"]["facing"] = "north".into(),
                _ => bad["callbacks"][cycle]["effects"]["unknown"] = true.into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "invalid effect case {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn reusable_tools_require_one_unchanged_item_and_bounded_increments() -> Result<(), String> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/world-callbacks/l6-tools.json"
        ))
        .map_err(|error| error.to_string())?;
        assert!(parse(&source.to_string()).is_ok());
        for count in [0, 2] {
            let mut bad = source.clone();
            bad["callbacks"][0]["item_on_target"]["count"] = count.into();
            assert!(parse(&bad.to_string()).is_err());
        }
        let mut bad = source.clone();
        bad["callbacks"][0]["item_on_target"]["replacement"] = "oteryn:item.tibia.i3304".into();
        assert!(parse(&bad.to_string()).is_err());
        for alternatives in [
            serde_json::json!(["oteryn:item.tibia.i3304"]),
            serde_json::json!(["oteryn:item.tibia.i9598", "oteryn:item.tibia.i9598"]),
            serde_json::json!([""]),
            serde_json::json!([
                "oteryn:item.a",
                "oteryn:item.b",
                "oteryn:item.c",
                "oteryn:item.d"
            ]),
        ] {
            let mut bad = source.clone();
            bad["callbacks"][0]["item_on_target"]["alternatives"] = alternatives;
            assert!(parse(&bad.to_string()).is_err());
        }
        for (field, value) in [
            ("preserve", serde_json::json!(true)),
            ("maximum", serde_json::json!(i64::MAX)),
            ("set", serde_json::json!(0)),
        ] {
            let mut bad = source.clone();
            bad["callbacks"][0]["storage"][1][field] = value;
            assert!(parse(&bad.to_string()).is_err(), "{field}");
        }
        Ok(())
    }

    #[test]
    fn authored_world_provenance_cannot_enter_the_pinned_source_registry() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/authored-world-callbacks.json");
        assert!(parse(source).is_err());
        parse_with_provenance(source, true)?;
        let lantern =
            include_str!("../../../../../content/quests/world-callbacks/lantern-standard.json");
        assert!(parse(lantern).is_err());
        parse_with_provenance(lantern, true)?;
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        value["callbacks"][0]["key"] = "oteryn:quest-callback/source-masquerade".into();
        assert!(parse_with_provenance(&value.to_string(), true).is_err());
        Ok(())
    }

    #[test]
    fn authored_world_entry_registers_from_its_document_alone() -> Result<(), String> {
        let mut document = serde_json::json!({
            "schema": 1,
            "provenance": "authored",
            "callbacks": [{
                "key": "oteryn:quest-callback/authored-entry-test/inspect",
                "quest": "oteryn:quest.authored.entry_test",
                "trigger": "step_in",
                "selector": {
                    "position": {"x": 1, "y": 1, "floor": -9},
                    "unique": null, "action": null, "appearance": null
                },
                "lever": null,
                "reversible": false,
                "passages": [],
                "teleport": null,
                "storage": [{
                    "track": "oteryn:quest-progress/entry-test/stage",
                    "minimum": 1, "maximum": 1, "set": 2
                }],
                "offerings": [],
                "return_on_failure": false,
                "success_message": "Noted.",
                "requires_world_admission": true,
                "sources": ["oteryn-authored:content/quests/authored-recipes/entry-test.json"]
            }]
        });
        let load = |document: &serde_json::Value| {
            load_callback_documents(&[("r4_entry_test.json", &document.to_string())], &[])
        };
        let key = "oteryn:quest-callback/authored-entry-test/inspect";
        let callbacks = load(&document)?;
        assert!(callbacks.iter().any(|callback| callback.key == key));
        // Only an entry names its provenance.
        for authored in [false, true] {
            assert!(parse_with_provenance(&document.to_string(), authored).is_err());
        }

        for (pointer, value) in [
            ("/provenance", serde_json::json!("donor")),
            ("/provenance", serde_json::Value::Null),
            (
                "/callbacks/0/key",
                serde_json::json!("oteryn:quest-callback/entry-test/inspect"),
            ),
            (
                "/callbacks/0/sources/0",
                serde_json::json!("oteryn:content/quests/authored-recipes/entry-test.json"),
            ),
        ] {
            let mut bad = document.clone();
            *bad.pointer_mut(pointer).ok_or(pointer)? = value;
            let error = load(&bad).err().ok_or(pointer)?;
            assert!(error.starts_with("r4_entry_test.json: "), "{error}");
        }
        document["callbacks"][0]["unknown"] = true.into();
        assert!(load(&document).is_err());
        Ok(())
    }

    #[test]
    fn lane_qengine_shared_access_rejects_ambiguous_or_unbounded_effects() -> Result<(), String> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        parse(&source.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let index = |name: &str| {
            callbacks
                .iter()
                .position(|c| c["key"].as_str().is_some_and(|k| k.ends_with(name)))
                .ok_or(name.to_owned())
        };
        let portals = index("thais-lighthouse-portals")?;
        let encounter = index("annihilator-entry")?;
        let cycle = index("triangle-tower-lever")?;
        for case in 0..8 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][portals]["effects"]["portals"]["portals"][1]["position"] = bad
                        ["callbacks"][portals]["effects"]["portals"]["portals"][0]["position"]
                        .clone()
                }
                1 => bad["callbacks"][portals]["effects"]["portals"]["lifetime_us"] = 0.into(),
                2 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"] =
                        serde_json::json!([])
                }
                3 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"][1]["to"] =
                        bad["callbacks"][encounter]["effects"]["encounter"]["players"][0]["to"]
                            .clone()
                }
                4 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["monsters"][0]["position"]
                        ["floor"] = 1.into()
                }
                5 => bad["callbacks"][cycle]["effects"]["item_cycle"]["create"] = 0.into(),
                6 => bad["callbacks"][cycle]["effects"]["facing"] = "north".into(),
                _ => bad["callbacks"][cycle]["effects"]["unknown"] = true.into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "invalid effect case {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn passage_state_guard_requires_a_reversible_removal_lever() -> Result<(), String> {
        let callback = parse(EMBEDDED)?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/giant-smithhammer")
            .ok_or("giant callback")?;
        assert!(callback.passages[0].require_state);
        let row = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
        for case in 0..5 {
            let mut bad = row.clone();
            match case {
                0 => bad["passages"][0]["require_state"] = 1.into(),
                1 => bad["passages"][0]["replacement"] = 390.into(),
                2 => bad["reversible"] = false.into(),
                3 => bad["lever"] = serde_json::Value::Null,
                _ => {
                    bad["trigger"] = "step_in".into();
                    bad["lever"] = serde_json::Value::Null;
                }
            }
            assert!(
                parse(&serde_json::json!({"schema": 1, "callbacks": [bad]}).to_string()).is_err()
            );
        }
        let mut legacy = row;
        legacy["passages"][0]
            .as_object_mut()
            .ok_or("passage")?
            .remove("require_state");
        let parsed = parse(&serde_json::json!({"schema": 1, "callbacks": [legacy]}).to_string())?;
        assert!(!parsed[0].passages[0].require_state);
        Ok(())
    }

    #[test]
    fn read_only_world_callback_has_no_quest_write_transition() -> Result<(), String> {
        let held: serde_json::Value = serde_json::from_str(include_str!("../../../../../tools/content-schema/quest-authoring/batch3_c/held-world/the_order_of_the_stag.json")).map_err(|e| e.to_string())?;
        let callbacks = parse(&serde_json::json!({"schema": 1, "callbacks": [held["callbacks"][1].clone(), held["callbacks"][3].clone()]}).to_string())?;
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
            &callbacks,
        )?;
        for callback in callbacks {
            assert!(
                catalogue.transition(&callback.key).is_none(),
                "read-only USE acquired a write transition"
            );
            assert!(catalogue.track(&callback.storage[0].track).is_some());
        }
        Ok(())
    }

    #[test]
    fn world_document_tracks_equal_the_registered_ones() -> Result<(), String> {
        let held: serde_json::Value = serde_json::from_str(include_str!("../../../../../tools/content-schema/quest-authoring/batch3_c/held-world/the_order_of_the_stag.json")).map_err(|e| e.to_string())?;
        let gate = serde_json::json!({"schema": 1, "callbacks": [held["callbacks"][1].clone()]});
        let quarry: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/world-callbacks/r4_quarry_survey.json"
        ))
        .map_err(|e| e.to_string())?;
        let mut catalogue = QuestStateCatalogue::empty("content-1").ok_or("catalogue")?;
        let mut expected = BTreeSet::new();
        // The second gate finds its track registered and creates nothing.
        for (document, created) in [(&gate, true), (&gate, false), (&quarry, true)] {
            let known = catalogue.tracks.len();
            catalogue = extend_callbacks(catalogue, &parse_entry(&document.to_string())?)?;
            expected.extend(crate::r4_entries::document_tracks(document));
            assert_eq!(catalogue.tracks.len() > known, created);
            assert!(catalogue.tracks.keys().eq(&expected));
        }
        Ok(())
    }

    #[test]
    fn read_only_world_callbacks_reject_mixed_mutations() -> Result<(), String> {
        let held: serde_json::Value = serde_json::from_str(include_str!("../../../../../tools/content-schema/quest-authoring/batch3_c/held-world/the_order_of_the_stag.json")).map_err(|e| e.to_string())?;
        for case in 0..4 {
            let mut callback = held["callbacks"][1].clone();
            match case {
                0 => callback["experience"] = 1.into(),
                1 => callback["storage"][0]["preserve"] = true.into(),
                2 => callback["lever"] = serde_json::json!([2772, 2773]),
                _ => callback["teleport"] = serde_json::Value::Null,
            }
            assert!(
                parse(&serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string())
                    .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn read_only_step_world_callback_has_no_quest_write_transition() -> Result<(), String> {
        let mut row: serde_json::Value = serde_json::from_str::<serde_json::Value>(EMBEDDED)
            .map_err(|e| e.to_string())?["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|row| row["key"] == "oteryn:quest-callback/formogar-hoist-3059")
            .ok_or("hoist")?
            .clone();
        for storage in row["storage"].as_array_mut().ok_or("storage")? {
            storage.as_object_mut().ok_or("storage")?.remove("preserve");
            storage["read_only"] = true.into();
        }
        let callbacks = parse(&serde_json::json!({"schema": 1, "callbacks": [row]}).to_string())?;
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
            &callbacks,
        )?;
        assert!(catalogue.transition(&callbacks[0].key).is_none());
        let mut row = serde_json::to_value(&callbacks[0]).map_err(|e| e.to_string())?;
        row["remote_teleport"] = serde_json::json!({
            "position": {"x": 32156, "y": 31125, "floor": -10},
            "appearance": 2772,
            "destination": {"x": 32157, "y": 31125, "floor": -11},
        });
        parse(&serde_json::json!({"schema": 1, "callbacks": [row.clone()]}).to_string())?;
        for case in 0..5 {
            let mut bad = row.clone();
            match case {
                0 => bad["remote_teleport"]["appearance"] = 0.into(),
                1 => bad["remote_teleport"]["position"]["floor"] = 1.into(),
                2 => bad["remote_teleport"]["destination"]["floor"] = 1.into(),
                3 => bad["storage"] = serde_json::json!([]),
                _ => bad["teleport"] = serde_json::Value::Null,
            }
            assert!(
                parse(&serde_json::json!({"schema": 1, "callbacks": [bad]}).to_string()).is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn dryad_garden_uses_source_unique_ids_in_both_directions() -> Result<(), String> {
        let callbacks = load()?;
        for (suffix, unique, destination) in [
            (
                "enter",
                33331,
                Position {
                    x: 33202,
                    y: 32012,
                    floor: -11,
                },
            ),
            (
                "leave",
                33332,
                Position {
                    x: 33264,
                    y: 32012,
                    floor: -7,
                },
            ),
        ] {
            let key = format!("oteryn:quest-callback/dryad-garden-{suffix}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            assert_eq!(callback.trigger, Trigger::Use);
            assert_eq!(callback.selector.unique, Some(unique));
            assert_eq!(callback.teleport, Some(destination));
            assert!(!callback.has_state());
            assert!(callback.sources.iter().all(|source| {
                source.starts_with("crystal:201189f871d23597b82caf88fd611454a2ddefb8:")
            }));
        }
        Ok(())
    }

    #[test]
    fn galthen_internal_teleport_selectors_load() -> Result<(), String> {
        let callbacks = load()?;
        for (key, from, appearance, to) in [
            (
                "galthen-iksupan-internal-1",
                (34038, 31726, -10),
                33017,
                (34000, 31733, -9),
            ),
            (
                "galthen-iksupan-internal-2",
                (34000, 31732, -9),
                33017,
                (34038, 31727, -10),
            ),
        ] {
            let position = |(x, y, floor)| Position { x, y, floor };
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-callback/{key}"))
                .ok_or(key)?;
            assert_eq!(callback.trigger, Trigger::Use);
            assert_eq!(callback.selector.position, Some(position(from)));
            assert_eq!(callback.selector.appearance, Some(appearance));
            assert_eq!(callback.teleport, Some(position(to)));
            assert_eq!(callback.effects.teleport_effect, Some(11));
            assert!(!callback.requires_durable_commit());
        }
        Ok(())
    }

    #[test]
    fn galthen_level_gated_routes_load_without_writing_quest_progress() -> Result<(), String> {
        let callbacks = load()?;
        for (suffix, trigger, from, to, level, appearance) in [
            (
                "forest-entry",
                Trigger::StepIn,
                (32424, 32500, -10),
                (32405, 32497, -10),
                250,
                None,
            ),
            (
                "forest-return",
                Trigger::StepIn,
                (32405, 32498, -10),
                (32424, 32498, -10),
                250,
                None,
            ),
        ] {
            let position = |(x, y, floor)| Position { x, y, floor };
            let key = format!("oteryn:quest-callback/galthen-{suffix}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(suffix)?;
            assert_eq!(callback.trigger, trigger);
            assert_eq!(callback.selector.position, Some(position(from)));
            assert_eq!(callback.selector.appearance, appearance);
            assert_eq!(callback.teleport, Some(position(to)));
            assert_eq!(callback.minimum_level, Some(level));
            assert!(callback.storage.is_empty());
            assert!(!callback.requires_durable_commit());
            assert_eq!(callback.return_on_failure, trigger == Trigger::StepIn);
        }
        let state = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for suffix in ["forest-entry", "forest-return"] {
            let key = format!("oteryn:quest-callback/galthen-{suffix}");
            assert!(state.catalogue().transition(&key).is_none());
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_accept_only_pinned_donor_revisions() -> Result<(), String> {
        let mut source: serde_json::Value =
            serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
        source["callbacks"]
            .as_array_mut()
            .ok_or("callbacks")?
            .truncate(1);
        for (provenance, accepted) in [
            (
                "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:script.lua:1",
                true,
            ),
            (
                "crystal:201189f871d23597b82caf88fd611454a2ddefb8:script.lua:1",
                true,
            ),
            ("crystal:unverified:script.lua:1", false),
            (
                "canary:201189f871d23597b82caf88fd611454a2ddefb8:script.lua:1",
                false,
            ),
            (
                "crystal:47dfd51f45280a59a1d3e50ba7edd573d7234446:script.lua:1",
                false,
            ),
            (
                "crystal:201189f871d23597b82caf88fd611454a2ddefb80:script.lua:1",
                false,
            ),
            ("tibiawiki:1203780", false),
        ] {
            source["callbacks"][0]["sources"] = serde_json::json!([provenance]);
            assert_eq!(parse(&source.to_string()).is_ok(), accepted, "{provenance}");
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_shortcut_preserves_the_source_storage_gate() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let c = load()?
            .into_iter()
            .find(|c| c.key.ends_with("liquid-black-shortcut"))
            .ok_or("shortcut")?;
        let catalogue = lowered.catalogue();
        let transition = catalogue.transition(&c.key).ok_or("transition")?;
        assert_eq!(
            catalogue.evaluate(transition, &Default::default(), 0),
            Err(super::super::QuestRefusal::StageMismatch)
        );
        for value in [4, 5] {
            let changes = catalogue
                .evaluate(
                    transition,
                    &std::collections::BTreeMap::from([(c.storage[0].track.clone(), value)]),
                    0,
                )
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!((changes[0].before, changes[0].after), (value, 5));
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_reject_ambiguous_and_unbounded_authoring() -> Result<(), String> {
        let source: serde_json::Value =
            serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let offerings = callbacks
            .iter()
            .position(|c| c["key"] == "oteryn:quest-callback/paradox-skulls")
            .ok_or("offerings callback")?;
        let item = callbacks
            .iter()
            .position(|c| c["key"] == "oteryn:quest-callback/fish-napping-key")
            .ok_or("item callback")?;
        for case in 0..10 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][0]["selector"] = serde_json::json!({"position":null,"unique":null,"action":null,"appearance":null})
                }
                1 => bad["callbacks"][0]["extra"] = true.into(),
                2 => {
                    bad["callbacks"][offerings]["offerings"][1] =
                        bad["callbacks"][offerings]["offerings"][0].clone()
                }
                3 => bad["callbacks"][offerings]["offerings"][0]["count"] = 101.into(),
                4 => bad["callbacks"][item]["item_on_target"]["target_replacement"] = 0.into(),
                5 => bad["callbacks"][0]["sources"] = serde_json::json!(["crystal:unverified"]),
                6 => bad["callbacks"][item]["item_on_target"]["replacement"] = "bad".into(),
                7 => {
                    bad["callbacks"][item]["item_on_target"]["replacement"] =
                        "oteryn:item.tibia.i3114".into();
                    bad["callbacks"][item]["item_on_target"]["count"] = 2.into();
                }
                8 => bad["callbacks"][item]["storage"] = serde_json::json!([]),
                _ => bad["callbacks"][0]["failure_message"] = "x".repeat(257).into(),
            }
            assert!(parse(&bad.to_string()).is_err(), "case {case}");
        }
        let mut bounded = source.clone();
        bounded["callbacks"] = serde_json::json!([]);
        for index in 0..MAX_CALLBACKS {
            let mut callback = source["callbacks"][0].clone();
            callback["key"] = format!("oteryn:quest-callback/bounded-{index}").into();
            bounded["callbacks"]
                .as_array_mut()
                .ok_or("callbacks")?
                .push(callback);
        }
        assert!(parse(&bounded.to_string()).is_ok());
        let mut extra = source["callbacks"][0].clone();
        extra["key"] = "oteryn:quest-callback/overflow".into();
        bounded["callbacks"]
            .as_array_mut()
            .ok_or("callbacks")?
            .push(extra);
        assert!(parse(&bounded.to_string()).is_err());
        for field in ["passages", "storage", "offerings"] {
            let mut bounded = source.clone();
            let entries = (0..MAX_EFFECTS).map(|index| match field {
                "passages" => serde_json::json!({"position":{"x":index,"y":1,"floor":-1},"appearance":1791}),
                "storage" => serde_json::json!({"track":format!("oteryn:quest-progress/bounded-{index}"),"minimum":-1,"maximum":1,"set":1}),
                _ => serde_json::json!({"position":{"x":index,"y":1,"floor":-1},"item":"oteryn:item.tibia.i3114","count":100}),
            }).collect::<Vec<_>>();
            bounded["callbacks"][offerings][field] = serde_json::json!(entries);
            assert!(parse(&bounded.to_string()).is_ok(), "{field} at its bound");
            let mut extra = bounded["callbacks"][offerings][field][0].clone();
            if field == "storage" {
                extra["track"] = "oteryn:quest-progress/overflow".into();
            } else {
                extra["position"]["x"] = 100.into();
            }
            bounded["callbacks"][offerings][field]
                .as_array_mut()
                .ok_or("entries")?
                .push(extra);
            assert!(
                parse(&bounded.to_string()).is_err(),
                "{field} past its bound"
            );
        }
        let mut bounded = source;
        bounded["callbacks"][0]["failure_message"] = "x".repeat(256).into();
        assert!(parse(&bounded.to_string()).is_ok());
        Ok(())
    }

    #[test]
    fn dream_courts_nexus_gateways_need_all_three_cleansed() -> Result<(), String> {
        let callbacks = load()?;
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        for (name, from, to) in [
            ("entry", (33618, 32546, -13), (32723, 32270, -8)),
            ("return", (32720, 32270, -8), (33618, 32544, -13)),
        ] {
            let key = format!("oteryn:quest-callback/dream-courts/nexus-gateway-{name}");
            let gate = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or("nexus gateway")?;
            let source = gate.selector.native.as_ref().ok_or("native source")?;
            let position = |(x, y, floor)| Position { x, y, floor };
            assert_eq!(source.position, position(from));
            assert_eq!(gate.teleport, Some(position(to)));
            assert!(gate.is_read_only() && gate.return_on_failure);
            let [storage] = gate.storage.as_slice() else {
                return Err("one questline guard".into());
            };
            assert_eq!(storage.minimum, 2);
            assert_eq!(
                lowered
                    .catalogue()
                    .track(&storage.track)
                    .ok_or("questline track")?
                    .quest,
                gate.quest
            );
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_three_bounded_action_classes_are_source_witnessed()
    -> Result<(), String> {
        let callbacks = load()?;
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        #[derive(Deserialize)]
        struct Witness {
            quest: String,
            tracks: BTreeMap<String, Option<String>>,
        }
        let witnesses: BTreeMap<String, Witness> = serde_json::from_str(include_str!(
            "../../tests/fixtures/authored_item_tracks.json"
        ))
        .map_err(|e| e.to_string())?;
        let mut witnessed = BTreeSet::new();
        for callback in callbacks.iter().filter(|c| {
            c.item_on_target.is_some()
                || c.key.ends_with("outlaw-camp-door")
                || c.key.ends_with("travelling-trader-delivery")
        }) {
            for storage in &callback.storage {
                if callback.key.starts_with("oteryn:quest-callback/authored-") {
                    let (group, _) = callback.key.rsplit_once('/').ok_or("callback group")?;
                    let expected_source = if let Some(witness) = witnesses.get(group) {
                        assert_eq!(callback.quest, witness.quest);
                        let source = witness.tracks.get(&storage.track).ok_or_else(|| {
                            format!("{}: unexpected track {}", callback.key, storage.track)
                        })?;
                        witnessed.insert((group, storage.track.as_str()));
                        source.as_deref()
                    } else {
                        let namespace = if callback.key
                            == "oteryn:quest-callback/authored-wrath-city-feed-prisoners"
                        {
                            assert_eq!(callback.quest, "oteryn:quest.wrath_of_the_emperor_quest");
                            "oteryn:quest-progress/wrath-city/"
                        } else if callback
                            .key
                            .starts_with("oteryn:quest-callback/authored-q115-face-")
                        {
                            assert_eq!(callback.quest, "oteryn:quest.roshamuul_quest");
                            "oteryn:quest-progress/roshamuul/dream-warden/"
                        } else {
                            "oteryn:quest-progress/chosen/"
                        };
                        assert!(storage.track.starts_with(namespace));
                        None
                    };
                    assert!(
                        callback
                            .sources
                            .iter()
                            .any(|s| s.starts_with("oteryn-authored:"))
                    );
                    assert_eq!(
                        lowered.source_track(&storage.track),
                        expected_source,
                        "donor source for {}",
                        storage.track
                    );
                } else {
                    assert!(
                        lowered.source_track(&storage.track).is_some(),
                        "{}",
                        storage.track
                    );
                }
                assert_eq!(
                    lowered
                        .catalogue()
                        .track(&storage.track)
                        .ok_or("track")?
                        .quest,
                    callback.quest
                );
            }
        }
        assert_eq!(
            witnessed.len(),
            witnesses.values().map(|w| w.tracks.len()).sum::<usize>()
        );
        let outlaw = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("outlaw-camp-door"))
            .ok_or("outlaw door")?;
        assert_eq!(
            (outlaw.selector.action, outlaw.lever),
            (Some(1108), Some([1642, 1643]))
        );
        assert_eq!(
            (outlaw.storage[0].minimum, outlaw.storage[0].maximum),
            (3, 3)
        );

        let key = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("fish-napping-key"))
            .ok_or("fish key")?;
        let item = key.item_on_target.as_ref().ok_or("item target")?;
        assert_eq!((&*item.item, item.count), ("oteryn:item.tibia.i7934", 1));
        assert_eq!(key.selector.action, Some(51394));

        let door = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("travelling-trader-delivery"))
            .ok_or("trader delivery")?;
        assert_eq!(
            (
                door.storage[0].minimum,
                door.storage[0].maximum,
                door.storage[0].set
            ),
            (3, 3, 4)
        );
        assert_eq!(door.selector.unique, Some(3020));
        Ok(())
    }

    /// PAR-W15: lever/step callbacks against Crystal `201189f8`
    /// (`quests/behemoth/action-lever.lua`, `others/actions_hellgate_lever.lua`,
    /// `liquid_black/movements_shortcut.lua`). Oteryn floors are stored as `-z`.
    #[test]
    fn w15_crystal_world_callback_parity() -> Result<(), String> {
        let callbacks = load()?;
        let find = |suffix: &str| {
            callbacks
                .iter()
                .find(|c| c.key.ends_with(suffix))
                .ok_or(suffix.to_string())
        };
        let row = |x: u16, y: u16, floor: i8, n: u16| -> Vec<Position> {
            (0..n).map(|i| Position { x: x + i, y, floor }).collect()
        };
        // Behemoth: uid 30009, one-way lever 2772 -> 2773, removes wall 1791 at
        // 33295..=33299, 31677, 15. MATCH.
        let behemoth = find("behemoth")?;
        assert_eq!(behemoth.trigger, Trigger::Use);
        assert_eq!(behemoth.selector.unique, Some(30009));
        assert_eq!(
            (behemoth.lever, behemoth.reversible),
            (Some([2772, 2773]), false)
        );
        assert_eq!(
            behemoth
                .passages
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>(),
            row(33295, 31677, -15, 5)
        );
        assert!(
            behemoth
                .passages
                .iter()
                .all(|p| p.appearance == 1791 && p.replacement.is_none())
        );
        // Hellgate bridge: aid 50027, reversible lever, water 622 <-> bridge 5770 at
        // 32627..=32629, 31699, 10. MATCH. DIFF: Crystal also moves a creature standing on
        // the bridge to 32630, 31699, 10; the Oteryn record has no creature push.
        let hellgate = find("hellgate-bridge")?;
        assert_eq!(hellgate.selector.action, Some(50027));
        assert_eq!(
            (hellgate.lever, hellgate.reversible),
            (Some([2772, 2773]), true)
        );
        assert_eq!(
            hellgate
                .passages
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>(),
            row(32627, 31699, -10, 3)
        );
        assert!(
            hellgate
                .passages
                .iter()
                .all(|p| p.appearance == 622 && p.replacement == Some(5770))
        );
        assert_eq!(hellgate.teleport, None);
        // Liquid Black shortcut: aid 57746 step-in, Visitor >= 4 sets 5 and teleports to
        // 33478, 31314, 7, otherwise pushes back. MATCH (the track's maximum is 5).
        let shortcut = find("liquid-black-shortcut")?;
        assert_eq!(shortcut.trigger, Trigger::StepIn);
        assert_eq!(shortcut.selector.action, Some(57746));
        assert_eq!(
            shortcut.teleport,
            Some(Position {
                x: 33478,
                y: 31314,
                floor: -7
            })
        );
        assert_eq!(
            (
                shortcut.storage[0].minimum,
                shortcut.storage[0].set,
                shortcut.return_on_failure
            ),
            (4, 5, true)
        );
        // MISSING: the Annihilator lever (Crystal `annihilator.lua`, uid 30015).
        assert!(callbacks.iter().all(|c| c.selector.unique != Some(30015)));
        Ok(())
    }
    #[test]
    fn qengine_l1_world_outfit_sources_are_narrowly_admitted() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-outfit-callbacks.json");
        assert_eq!(parse(source)?.len(), 2);
        for edit in 0..3 {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => value["callbacks"][0]["effects"]["outfit_reward"] = serde_json::Value::Null,
                1 => value["callbacks"][0]["effects"]["outfit_reward"]["addons"] = 4.into(),
                _ => {
                    for state in value["callbacks"][0]["storage"]
                        .as_array_mut()
                        .ok_or("storage")?
                    {
                        state["set"] = state["minimum"].clone();
                    }
                }
            }
            assert!(
                parse(&value.to_string()).is_err(),
                "invalid wardrobe edit {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn lane_qengine_l1_world_outfit_sources_are_narrowly_admitted() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-outfit-callbacks.json");
        assert_eq!(parse(source)?.len(), 2);
        for edit in 0..3 {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => value["callbacks"][0]["effects"]["outfit_reward"] = serde_json::Value::Null,
                1 => value["callbacks"][0]["effects"]["outfit_reward"]["addons"] = 4.into(),
                _ => {
                    for state in value["callbacks"][0]["storage"]
                        .as_array_mut()
                        .ok_or("storage")?
                    {
                        state["set"] = state["minimum"].clone();
                    }
                }
            }
            assert!(
                parse(&value.to_string()).is_err(),
                "invalid wardrobe edit {edit}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod reusable_tool_tests {
    use super::*;

    #[test]
    fn reusable_tools_require_one_item_and_forbid_inventory_replacement() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/authored-world-callbacks.json");
        let valid: serde_json::Value = serde_json::from_str(source).map_err(|e| e.to_string())?;
        let callbacks = parse_with_provenance(source, true)?;
        let index = callbacks
            .iter()
            .position(|callback| callback.key == "oteryn:quest-callback/authored-life-ring-pick")
            .ok_or("pick")?;
        assert!(
            callbacks[index]
                .item_on_target
                .as_ref()
                .ok_or("tool")?
                .reusable
        );
        for case in 0..3 {
            let mut invalid = valid.clone();
            let tool = &mut invalid["callbacks"][index]["item_on_target"];
            match case {
                0 => tool["count"] = 0.into(),
                1 => tool["count"] = 2.into(),
                _ => tool["replacement"] = "oteryn:item.tibia.i3031".into(),
            }
            assert!(
                parse_with_provenance(&invalid.to_string(), true).is_err(),
                "invalid reusable tool case {case}"
            );
        }
        // The absent default remains absent in old callback receipt hashes.
        let mut legacy = valid;
        legacy["callbacks"][index]["item_on_target"]["reusable"] = false.into();
        let parsed = parse_with_provenance(&legacy.to_string(), true)?;
        let encoded = serde_json::to_value(parsed[index].item_on_target.as_ref().ok_or("tool")?)
            .map_err(|e| e.to_string())?;
        assert!(encoded.get("reusable").is_none());
        Ok(())
    }
}

#[cfg(test)]
mod tool_tests;

#[cfg(test)]
mod disguise_tests {
    use super::*;
    #[test]
    fn quest_disguise_requires_an_exact_earning_transition_and_bounded_native_identity()
    -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-venore-machine-9")
            .ok_or("fixture callback")?;
        // Maintenance now records each machine independently. Exercise the
        // disguise validator with an earning transition into the test range.
        callback.storage[0].set = 10;
        let rule = Disguise {
            track: callback.storage[0].track.clone(),
            minimum: 10,
            maximum: 12,
            creature: "oteryn:creature.percht".into(),
        };
        assert!(rule.valid_for(&callback));
        let legacy = serde_json::to_vec(&callback).map_err(|e| e.to_string())?;
        callback.disguise = None;
        assert_eq!(
            serde_json::to_vec(&callback).map_err(|e| e.to_string())?,
            legacy
        );
        for mut bad in [rule.clone(), rule.clone(), rule.clone(), rule.clone()]
            .into_iter()
            .enumerate()
        {
            match bad.0 {
                0 => bad.1.minimum = 0,
                1 => bad.1.maximum = 9,
                2 => bad.1.maximum = 65536,
                _ => bad.1.creature = "client:creature/percht".into(),
            }
            assert!(!bad.1.valid_for(&callback));
        }
        callback.storage[0].preserve = true;
        assert!(!rule.valid_for(&callback));
        let mut tracks = std::collections::BTreeMap::new();
        for value in [9, 10, 12, 13] {
            tracks.insert(rule.track.clone(), value);
            assert_eq!(rule.active(&tracks), (10..=12).contains(&value));
        }
        Ok(())
    }
}

#[cfg(test)]
mod worldchg_grimvale_tests {
    #![allow(
        clippy::expect_used,
        reason = "canonical native source fixtures must exist"
    )]
    use super::*;

    #[test]
    fn worldchg_mage_native_entry_and_escape_are_stateless() {
        let callbacks = load().expect("canonical callbacks");
        let entry = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/mages-tower-entry")
            .expect("native Mage entry callback");
        let exit = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/mages-tower-exit")
            .expect("native Mage escape callback");
        assert_eq!(
            entry.selector.position,
            Some(Position {
                x: 33143,
                y: 31527,
                floor: -2
            })
        );
        assert_eq!(entry.selector.appearance, Some(10840));
        assert_eq!(
            entry.selector.unique, None,
            "startup UID is not retained B3 metadata"
        );
        assert_eq!(
            entry.teleport,
            Some(Position {
                x: 32942,
                y: 31594,
                floor: -8
            })
        );
        assert_eq!(
            world_change_requirement(&entry.key),
            Some(("the_mage_s_tower", None))
        );
        assert_eq!(
            exit.selector.position,
            Some(Position {
                x: 32942,
                y: 31592,
                floor: -8
            })
        );
        assert_eq!(exit.selector.appearance, Some(10842));
        assert_eq!(
            exit.teleport,
            Some(Position {
                x: 33143,
                y: 31528,
                floor: -2
            })
        );
        assert_eq!(
            world_change_requirement(&exit.key),
            None,
            "escape always remains available"
        );
        assert!(entry.storage.is_empty() && exit.storage.is_empty());
    }

    #[test]
    fn worldchg_grimvale_source_entry_is_exact_and_leaves_travel_stateless() -> Result<(), String> {
        let callbacks = load()?;
        let entry = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/grimvale-full-moon-entry")
            .ok_or("Grimvale's source encounter entry has no native callback")?;
        assert_eq!(entry.trigger, Trigger::StepIn);
        assert_eq!(
            entry.selector.position,
            Some(Position {
                x: 33430,
                y: 31537,
                floor: -11
            })
        );
        assert_eq!(entry.selector.appearance, Some(22761));
        assert_eq!(
            entry.selector.action, None,
            "literal source position binds bootstrap markers absent from B3"
        );
        assert_eq!(
            entry.teleport,
            Some(Position {
                x: 33419,
                y: 31539,
                floor: -10
            })
        );
        assert!(
            entry.storage.is_empty(),
            "the moon gate must not fabricate personal quest progress"
        );
        assert_eq!(
            world_change_requirement(&entry.key),
            Some(("grimvale", None))
        );
        assert!(entry.offerings.is_empty());
        assert!(entry.return_on_failure);
        let ordinary = callbacks
            .iter()
            .filter(|callback| {
                callback.key.starts_with("oteryn:quest-callback/grimvale-")
                    && callback.key != entry.key
            })
            .collect::<Vec<_>>();
        assert_eq!(ordinary.len(), 9);
        assert!(
            ordinary
                .iter()
                .all(|callback| !callback.has_personal_state()
                    && world_change_requirement(&callback.key).is_none())
        );
        Ok(())
    }
}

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
mod srv7_mount_reward_tests {
    #[test]
    fn srv7_world_mount_reward_requires_once_only_progress() -> Result<(), String> {
        let mut value: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-outfit-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        let callback = &mut value["callbacks"][0];
        callback["effects"]
            .as_object_mut()
            .ok_or("effects")?
            .remove("outfit_reward");
        callback["requires_world_admission"] = true.into();
        callback["effects"]["mount_reward"] =
            serde_json::json!({"mount":"oteryn:content.mount.reliable_ram"});
        callback["sources"] = serde_json::json!([
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/targuna/actions_reliable_ram.lua:20-50"
        ]);
        super::parse(&value.to_string())?;
        for storage in value["callbacks"][0]["storage"]
            .as_array_mut()
            .ok_or("storage")?
        {
            storage["set"] = storage["minimum"].clone();
        }
        assert!(
            super::parse(&value.to_string()).is_err(),
            "repeatable mount grants must fail closed"
        );
        Ok(())
    }
}

#[cfg(test)]
mod m07_trials_tests;

#[cfg(test)]
mod qn1_lifecycle_tests {
    #[test]
    fn uneasy_alliance_crystal_has_fenced_ten_second_reset() -> Result<(), String> {
        let callbacks = super::load()?;
        let callback = callbacks
            .iter()
            .find(|c| c.key.ends_with("uneasy-alliance-crystal"))
            .ok_or("missing native crystal callback")?;
        assert_eq!(callback.selector.action, Some(40030));
        assert_eq!(callback.effects.transform, Some(10187));
        let value = serde_json::to_value(&callback.effects).map_err(|e| e.to_string())?;
        assert_eq!(value["reset_after_ms"], 10000);
        assert_eq!(callback.storage[0].minimum, 3);
        assert_eq!(callback.storage[0].maximum, 3);
        assert_eq!(callback.storage[0].set, 4);
        let lowered =
            crate::quest::loader::load_embedded_quest_state("qn1").map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        super::parse(&serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string())?;
        let transition = catalogue.transition(&callback.key).ok_or("transition")?;
        let track = callback.storage[0].track.clone();
        let stored = std::collections::BTreeMap::from([(track.clone(), 3)]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!((changes[0].before, changes[0].after), (3, 4));
        for wrong_stage in [0, 2, 4, 5] {
            assert!(
                catalogue
                    .evaluate(
                        transition,
                        &std::collections::BTreeMap::from([(track.clone(), wrong_stage)]),
                        0
                    )
                    .is_err()
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod qn1_cells_tests {
    #[test]
    fn children_levers_bind_both_completion_branches() -> Result<(), String> {
        let callbacks = super::load()?;
        let levers: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("qn1-children-lever-"))
            .collect();
        assert_eq!(levers.len(), 10);
        for callback in levers {
            assert!(
                callback.selector.native.is_none(),
                "Children lever inherited another quest's alias"
            );
            super::parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string())?;
            assert_eq!(callback.lever, Some([9125, 9126]));
            assert_eq!(callback.effects.reset_after_ms, Some(5000));
            assert_eq!(callback.storage[0].minimum, 14);
            assert_eq!(callback.storage[0].maximum, 14);
        }
        Ok(())
    }
}

#[cfg(test)]
mod srv7_mount_reward_replay_tests {}

#[cfg(test)]
mod srvenc_live_requirements_tests {
    use super::*;

    #[test]
    fn m03_chosen_entry_refuses_loosened_guards_and_unqualified_sources() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/m03/pits-of-inferno-entry")
            .ok_or("registered PoI")?;
        let original = serde_json::to_value(callback).map_err(|error| error.to_string())?;
        for case in 0..5 {
            let mut value = original.clone();
            match case {
                0 => value["minimum_level"] = 79.into(),
                1 => value["character_requirements"]["premium"] = false.into(),
                2 => value["character_requirements"] = serde_json::Value::Null,
                3 => value["sources"] = serde_json::json!(["https://example.com/unqualified"]),
                _ => value["selector"]["native"]["ordinal"] = 1.into(),
            }
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[value]}).to_string()).is_err(),
                "M03 accepted altered profile {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn m03_live_premium_requirement_is_native_bound() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| callback.requires_world_admission && !callback.storage.is_empty())
            .ok_or("world fixture")?;
        let mut value = serde_json::to_value(callback).map_err(|error| error.to_string())?;
        value["character_requirements"] = serde_json::json!({"premium":true});
        let packet = |value: &serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[value]}).to_string()
        };
        let admitted = parse(&packet(&value))?;
        assert!(gated_binding(&admitted[0])?.is_some());
        value["character_requirements"]["premium"] = false.into();
        assert!(parse(&packet(&value)).is_err());
        Ok(())
    }

    #[test]
    fn m03_character_requirements_are_registered_and_bound() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| callback.requires_world_admission && !callback.storage.is_empty())
            .ok_or("world fixture")?;
        let baseline = gated_binding(&callback);
        let mut value = serde_json::to_value(callback).map_err(|error| error.to_string())?;
        value["character_requirements"] = serde_json::json!({"promoted":true,"blessings":["oteryn:blessing.the_spiritual_shielding"]});
        let packet = |value: &serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[value]}).to_string()
        };
        let admitted = parse(&packet(&value))?;
        assert_ne!(gated_binding(&admitted[0]), baseline);
        value["requires_world_admission"] = false.into();
        assert!(parse(&packet(&value)).is_err());
        value["requires_world_admission"] = true.into();
        for invalid in [
            serde_json::json!({}),
            serde_json::json!({"blessings":["invalid"]}),
            serde_json::json!({"blessings":["oteryn:blessing.a","oteryn:blessing.a"]}),
        ] {
            value["character_requirements"] = invalid;
            assert!(parse(&packet(&value)).is_err());
        }
        Ok(())
    }
}

#[cfg(test)]
mod daily_tests {
    use super::*;

    #[test]
    fn bigfoot_daily_tools_bind_the_selected_item_and_active_attempt() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(loaded.catalogue())?;
        for target in 15809..=15815 {
            let key = format!("oteryn:quest-callback/bigfoot-daily/matchmaker-{target}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(key)?;
            let tool = callback.item_on_target.as_ref().ok_or("matchmaker tool")?;
            assert_eq!(callback.selector.appearance, Some(target));
            assert_eq!(tool.item, "oteryn:item.tibia.i15801");
            assert!(tool.selected_instance);
            assert!(!tool.reusable);
            assert!(callback.storage.iter().any(|entry| {
                entry.track.ends_with("/matchmaker_id_needed")
                    && entry.minimum == i64::from(target)
                    && entry.maximum == i64::from(target)
            }));
            assert!(callback.storage.iter().any(
                |entry| entry.track.ends_with("/mission_matchmaker")
                    && entry.minimum == 1
                    && entry.maximum == 1
            ));
            assert!(callback.storage.iter().any(
                |entry| entry.track.ends_with("/matchmaker_status")
                    && entry.minimum == 0
                    && entry.maximum == 0
                    && entry.set == 1
            ));
        }
        let repairs: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/bigfoot-daily/crystal-keeper-")
            })
            .collect();
        assert_eq!(repairs.len(), 34);
        let captured = include_str!(
            "../../../../../tools/content-schema/quest-authoring/batch3_status/bigfoot_burden.json"
        );
        let (_, range) = captured
            .split_once("reset po random")
            .ok_or("repair source")?;
        let (range, _) = range.split_once("s;").ok_or("repair delay")?;
        let (minimum, maximum) = range.split_once("..").ok_or("repair range")?;
        let source_delay = [
            minimum.parse::<u16>().map_err(|error| error.to_string())?,
            maximum.parse::<u16>().map_err(|error| error.to_string())?,
        ];
        for repair in repairs {
            let tool = repair.item_on_target.as_ref().ok_or("repair tool")?;
            assert_eq!(tool.item, "oteryn:item.tibia.i15703");
            assert!(tool.selected_instance && tool.reusable);
            assert!(matches!(repair.selector.appearance, Some(15712 | 15796)));
            assert_eq!(repair.effects.transform, Some(15800));
            assert_eq!(
                repair.effects.magic.as_ref().map(|magic| magic.effect),
                Some(38)
            );
            assert_eq!(repair.effects.reset_after_ms, None);
            assert_eq!(repair.effects.random_reset_seconds, Some(source_delay));
            assert!(repair.storage.iter().any(|entry| {
                entry.track.ends_with("/repaired_crystal_count")
                    && entry.minimum == 0
                    && entry.maximum == 4
                    && entry.increment
                    && entry.set == 1
            }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod spike_daily_tests {
    use super::*;

    #[test]
    fn spike_tools_require_their_map_target_and_distinct_attempt_state() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(loaded.catalogue())?;
        for (task, appearance, targets, steps) in [
            ("upper-pacifier", 19208, 18, 2),
            ("middle-mushroom", 19215, 10, 2),
            ("middle-charge", 19217, 6, 4),
        ] {
            let selected: Vec<_> = callbacks
                .iter()
                .filter(|callback| {
                    callback
                        .key
                        .starts_with(&format!("oteryn:quest-callback/spike-daily/{task}-"))
                })
                .collect();
            assert_eq!(selected.len(), targets * steps, "{task}");
            let positions: BTreeSet<_> = selected
                .iter()
                .filter_map(|callback| callback.selector.position)
                .collect();
            assert_eq!(positions.len(), targets, "{task}");
            for callback in selected {
                let tool = callback
                    .item_on_target
                    .as_ref()
                    .ok_or("selected quest tool")?;
                assert!(tool.selected_instance);
                assert_eq!(callback.selector.appearance, Some(appearance));
                let transition = primary_transition(callback)?;
                assert!(loaded.catalogue().transition(&transition.key).is_some());
                let report = match task {
                    "upper-pacifier" if callback.key.ends_with("-final") => {
                        Some("Report the task to Gnomilly.")
                    }
                    "middle-mushroom" if callback.key.ends_with("-final") => {
                        Some("Report the task to Gnombold.")
                    }
                    _ => None,
                };
                assert_eq!(
                    callback.success_message.as_deref(),
                    report,
                    "{}",
                    callback.key
                );
                if task == "middle-mushroom" {
                    assert!(callback.storage.iter().any(|entry| {
                        entry.track.contains("/middle_mushroom/")
                            && entry.minimum == 0
                            && entry.maximum == 0
                            && entry.set == 1
                    }));
                } else {
                    assert_eq!(callback.effects.reset_after_ms, Some(120_000));
                    assert!(callback.effects.transform.is_some());
                }
                if task == "middle-charge" && tool.item == "oteryn:item.tibia.i19207" {
                    let guard = &callback.storage[0];
                    assert_eq!((guard.minimum, guard.maximum, guard.set), (-1, 2, 1));
                }
                if task == "middle-charge"
                    && tool.replacement.as_deref() == Some("oteryn:item.tibia.i19218")
                {
                    assert!(callback.effects.magic.is_none());
                    assert!(callback.effects.random_relocation.is_none());
                } else if task == "middle-charge" {
                    assert!(callback.effects.random_relocation.is_some());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod depths_survey_tests {
    use super::*;

    #[test]
    fn dangerous_depths_surveys_register_tools_sites_and_per_attempt_mints() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = load_for(catalogue)?;
        for (task, tool, site_count) in [
            ("measurements", "oteryn:item.tibia.i27307", 5),
            ("charting", "oteryn:item.tibia.i27308", 6),
        ] {
            let stem = format!("oteryn:quest-callback/dangerous-depths-daily/{task}-");
            let cache = callbacks
                .iter()
                .find(|callback| callback.key == format!("{stem}tool"))
                .ok_or("survey tool cache")?;
            assert_eq!(
                cache
                    .item_reward()
                    .as_ref()
                    .map(|reward| reward.item.as_str()),
                Some(tool)
            );
            assert!(cache.effects.item_reward_per_use);
            let empty = callbacks
                .iter()
                .find(|callback| callback.key == format!("{stem}tool-empty"))
                .ok_or("empty survey tool cache")?;
            assert_eq!(cache.selector, empty.selector);
            assert!(empty.is_read_only());
            assert_eq!(empty.storage[0].minimum, 2);
            assert_eq!(empty.storage[0].maximum, 2);
            assert_eq!(
                empty.success_message.as_deref(),
                Some(if task == "charting" {
                    "You can not use this item again."
                } else {
                    "It is empty."
                })
            );
            let sites: Vec<_> = callbacks
                .iter()
                .filter(|callback| {
                    callback.key.starts_with(&stem) && callback.item_on_target.is_some()
                })
                .collect();
            assert_eq!(sites.len(), site_count);
            let mut positions = BTreeSet::new();
            let mut unique_flags = BTreeSet::new();
            for site in sites {
                assert!(positions.insert(site.selector.position.ok_or("survey position")?));
                let [minimum, maximum] =
                    site.effects.direct_use_area.ok_or("direct survey area")?;
                let magic = site.effects.magic.as_ref().ok_or("survey success effect")?;
                assert!(
                    magic.position.is_none(),
                    "{} must publish at the surveyor's tile, including {minimum:?}",
                    site.key
                );
                assert!(site.admits_direct_use(minimum));
                assert!(site.admits_direct_use(maximum));
                assert!(!site.admits_direct_use(Position {
                    floor: minimum.floor + 1,
                    ..minimum
                }));
                assert!(!site.admits_direct_use(Position {
                    x: maximum.x + 1,
                    ..maximum
                }));
                assert!(
                    site.item_on_target
                        .as_ref()
                        .is_some_and(|item| item.item == tool
                            && item.selected_instance
                            && item.reusable)
                );
                let site_flag = site
                    .storage
                    .iter()
                    .find(|state| state.minimum == 0 && state.maximum == 0 && state.set == 1)
                    .ok_or("survey flag")?;
                assert!(unique_flags.insert(&site_flag.track));
                let transition = primary_transition(site)?;
                assert!(catalogue.transition(&transition.key).is_some());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod great_dragon_hunt_tests {
    #[test]
    fn explorer_use_lowers_the_donor_start_and_dragon_leather() -> Result<(), String> {
        let callback = super::load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/great-dragon-hunt-explorer")
            .ok_or("explorer USE callback")?;
        assert_eq!(callback.trigger, super::Trigger::Use);
        assert_eq!(callback.selector.action, Some(50806));
        assert_eq!(callback.selector.appearance, Some(21412));
        let reward = callback
            .item_reward()
            .as_ref()
            .ok_or("dragon leather reward")?;
        assert_eq!(
            (reward.item.as_str(), reward.count),
            ("oteryn:item.tibia.i5882", 1)
        );
        let loaded = super::super::loader::load_embedded_quest_state("dragon-hunt")
            .map_err(|error| format!("{error:?}"))?;
        let transition = loaded
            .catalogue()
            .transition(&callback.key)
            .ok_or("explorer transition")?;
        assert_eq!(transition.effects.len(), 3);
        assert!(callback.storage.iter().any(|state| {
            state.track.ends_with("/warrior_skeleton")
                && state.minimum == 0
                && state.maximum == 0
                && state.set == 1
        }));
        assert!(
            callback
                .storage
                .iter()
                .any(|state| { state.track.ends_with("/dragon_counter") && state.set == 0 })
        );
        assert!(
            callback
                .storage
                .iter()
                .any(|state| { state.track.ends_with("/quest_line") && state.set == 1 })
        );
        Ok(())
    }
}

#[cfg(test)]
mod ape_city_map_tests {
    use super::*;

    #[test]
    fn ape_city_callbacks_are_admitted_by_the_world_loader() -> Result<(), String> {
        let callbacks = load()?;
        let ape: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == "oteryn:quest.the_ape_city_quest")
            .collect();
        let decipher = ape
            .iter()
            .find(|callback| callback.selector.action == Some(12124))
            .ok_or("parchment step")?;
        assert_eq!(decipher.trigger, Trigger::StepIn);
        assert_eq!(decipher.storage[0].minimum, 7);
        assert_eq!(decipher.storage[1].set, 1);
        assert_eq!(
            ape.iter()
                .filter(|callback| {
                    callback.selector.action == Some(12129)
                        && callback.lever == Some([2772, 2773])
                        && callback.effects.reset_after_ms == Some(600_000)
                })
                .count(),
            6
        );
        for unique in [1040, 1041, 9257] {
            assert!(
                ape.iter()
                    .any(|callback| callback.selector.unique == Some(unique))
            );
        }
        let casks: Vec<_> = ape
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/ape-city-cask-")
            })
            .collect();
        assert_eq!(casks.len(), 7);
        for cask in casks {
            let tool = cask.item_on_target.as_ref().ok_or("cask tool")?;
            assert_eq!(tool.item, "oteryn:item.tibia.i3304");
            assert!(tool.reusable && tool.selected_instance);
            assert_eq!(cask.storage.len(), 1);
            assert_eq!(cask.storage[0].maximum, 2);
            assert_eq!(cask.storage[0].add, Some(1));
            assert_eq!(cask.storage[0].set, 3);
            assert_eq!(cask.effects.transform, Some(3134));
            assert_eq!(cask.effects.reset_after_ms, Some(180_000));
        }
        let destroy = ape
            .iter()
            .find(|callback| callback.key.ends_with("/ape-city-destroy-monument"))
            .ok_or("monument callback")?;
        let tool = destroy.item_on_target.as_ref().ok_or("monument tool")?;
        assert_eq!(tool.item, "oteryn:item.tibia.i4835");
        assert!(tool.selected_instance);
        assert!(!tool.reusable);
        assert_eq!(destroy.storage[0].minimum, 17);
        assert_eq!(destroy.storage[1].set, 1);
        assert_eq!(destroy.effects.transform, Some(4851));
        Ok(())
    }

    #[test]
    fn beginning_cellar_and_tool_chests_are_admitted_by_the_world_loader() -> Result<(), String> {
        let callbacks = load()?;
        let cellar = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("/beginning-santiago-cellar"))
            .ok_or("beginning cellar")?;
        assert_eq!(cellar.trigger, Trigger::StepIn);
        assert_eq!(cellar.storage[0].minimum, 5);
        assert!(
            (cellar.storage[0].minimum..=cellar.storage[0].maximum).contains(&6),
            "the active cockroach task must allow returning to the cellar"
        );
        assert_eq!(cellar.storage[0].set, 6);
        assert!(cellar.return_on_failure);
        assert_eq!(cellar.teleport.ok_or("cellar destination")?.floor, -7);

        for (unique, item) in [
            (50080, "oteryn:item.tibia.i2853"),
            (50093, "oteryn:item.tibia.i3457"),
            (50094, "oteryn:item.tibia.i3003"),
        ] {
            let chest = callbacks
                .iter()
                .find(|callback| callback.selector.unique == Some(unique))
                .ok_or("beginning chest")?;
            assert_eq!(chest.quest, "oteryn:quest.the_beginning_quest");
            assert_eq!(chest.trigger, Trigger::Use);
            let reward = chest.item_reward.as_ref().ok_or("beginning chest reward")?;
            assert_eq!(reward.item, item);
            assert_eq!(reward.count, 1);
            if unique == 50080 {
                assert_eq!(reward.contents.len(), 1);
                assert_eq!(reward.contents[0].item, "oteryn:item.tibia.i3562");
            } else {
                assert!(reward.contents.is_empty());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn ape_city_amphoras_and_dread_lord_benefits_are_admitted() -> Result<(), String> {
    use std::collections::BTreeMap;

    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let by_uid = |uid| {
        callbacks
            .iter()
            .find(|callback| {
                callback.selector.unique == Some(uid) && callback.selector.native.is_some()
            })
            .ok_or_else(|| format!("native callback UID {uid}"))
    };

    let gate = by_uid(9258)?;
    assert_eq!(gate.trigger, Trigger::StepIn);
    assert!(gate.return_on_failure);
    assert_eq!(gate.world_requirements.len(), 4);
    for uid in 40092..=40095 {
        let strike = by_uid(uid)?;
        assert_eq!(strike.trigger, Trigger::Use);
        assert!(strike.item_on_target.as_ref().is_some_and(|tool| {
            tool.item == "oteryn:item.tibia.i4835" && tool.selected_instance && tool.reusable
        }));
        assert_eq!(strike.effects.reset_after_ms, Some(300_000));
        assert!(gate.world_requirements.iter().any(|requirement| {
            Some(requirement.position) == strike.selector.position
                && Some(requirement.appearance) == strike.effects.transform
        }));
        let transition = catalogue
            .transition(&strike.key)
            .ok_or("amphora transition")?;
        for (stage, eligible) in [(16, false), (17, true), (18, true)] {
            let tracks = BTreeMap::from([(strike.storage[0].track.clone(), stage)]);
            assert_eq!(catalogue.evaluate(transition, &tracks, 0).is_ok(), eligible);
        }
    }

    for uid in [3047, 3054, 3055, 3056] {
        let benefit = by_uid(uid)?;
        let transition = catalogue
            .transition(&benefit.key)
            .ok_or("Dread Lord transition")?;
        let rank = benefit.storage[0].track.clone();
        let nightmare = rank.replace("brotherhood_", "nightmare_");
        for (brotherhood, nightmare_rank, eligible) in [
            (3, 0, false),
            (0, 3, false),
            (4, 0, true),
            (0, 4, uid != 3047),
        ] {
            let tracks = BTreeMap::from([
                (rank.clone(), brotherhood),
                (nightmare.clone(), nightmare_rank),
            ]);
            assert_eq!(
                catalogue.evaluate(transition, &tracks, 0).is_ok(),
                eligible,
                "UID {uid}"
            );
        }
        if uid == 3047 {
            assert_eq!(benefit.trigger, Trigger::Use);
            assert_eq!(benefit.offerings.len(), 1);
            assert!(benefit.item_reward().is_none());
            let scene = benefit
                .effects
                .scene
                .as_ref()
                .ok_or("Crystal offering output")?;
            let [created] = scene.open.as_slice() else {
                return Err("expected one offering output".into());
            };
            assert_eq!(created.position, benefit.offerings[0].position);
            assert_eq!(created.create, Some(7845));
            assert_eq!(benefit.effects.reset_after_ms, Some(4000));
        } else {
            assert_eq!(benefit.trigger, Trigger::StepIn);
            assert!(benefit.teleport.is_some() && benefit.return_on_failure);
            assert!(benefit.item_on_target.as_ref().is_some_and(|crystal| {
                crystal.on_step && !crystal.reusable && crystal.item == "oteryn:item.tibia.i5021"
            }));
        }
    }
    Ok(())
}

#[cfg(test)]
mod secret_library_tests {
    use super::*;

    #[test]
    fn secret_library_production_callbacks_and_room_deaths_load() -> Result<(), String> {
        let callbacks = load()?;
        let deaths = super::super::source_deaths::rules()?;
        for name in ["ghulosh", "gorzindel", "lokathmor", "mazzinor", "oberon"] {
            let key = format!("oteryn:quest-callback/secret-library/{name}");
            let row = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            let encounter = row.effects.encounter.as_ref().ok_or("Library room")?;
            assert_eq!(encounter.phase, Some(EncounterPhase::SecretLibrary));
            assert!(
                deaths
                    .iter()
                    .any(|rule| rule.matches_creature(&encounter.monsters[0].creature))
            );
        }
        let finale = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-callback/secret-library/finale")
            .ok_or("Library finale")?;
        let finale = finale.effects.encounter.as_ref().ok_or("finale room")?;
        assert_eq!(finale.players.len(), 10);
        assert!(finale.monsters.is_empty());
        let loaded = super::super::loader::load_embedded_quest_state("q115-test")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            loaded
                .catalogue()
                .transition("oteryn:quest-transition/secret-library/finale")
                .is_some()
        );
        assert!(
            loaded
                .catalogue()
                .transition("oteryn:quest-reward/secret-library/cerebrir-report")
                .is_some()
        );
        let entry = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-callback/secret-library/scythe-entry")
            .ok_or("Library entry")?;
        let tool = entry.item_on_target.as_ref().ok_or("entry tool")?;
        assert!(tool.reusable && tool.selected_instance && tool.alternatives.is_empty());
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn troll_sabotage_registers_six_native_steps() -> Result<(), String> {
    let callbacks = load()?;
    let steps = callbacks
        .iter()
        .filter(|callback| callback.quest == "oteryn:quest.troll_sabotage_quest")
        .collect::<Vec<_>>();
    assert_eq!(steps.len(), 6);
    assert!(steps.iter().all(|callback| {
        callback.trigger == Trigger::StepIn && callback.selector.native.is_some()
    }));
    Ok(())
}

#[cfg(test)]
#[test]
fn troll_sabotage_step_requirements_and_jump_clock() -> Result<(), String> {
    let callbacks = load()?;
    let jump = callbacks
        .iter()
        .find(|c| c.key.ends_with("troll-sabotage/jump-north"))
        .ok_or("north jump")?;
    let guard = jump.step_requirements.as_ref().ok_or("step guard")?;
    let source = jump
        .selector
        .native
        .as_ref()
        .ok_or("native selector")?
        .position;
    assert!(guard.matches_previous(guard.previous_positions.first().copied()));
    assert!(!guard.matches_previous(Some(source)));
    assert!(!guard.matches_previous(None));
    let equipped = guard.equipped.as_ref().ok_or("equipped boots")?;
    let boots = equipped.items.first().ok_or("boots definition")?;
    assert!(equipped.matches(StepEquipmentSlot::Feet, boots));
    assert!(!equipped.matches(StepEquipmentSlot::Head, boots));
    assert!(!equipped.matches(StepEquipmentSlot::Feet, "oteryn:item.tibia.i5460"));

    let state = super::loader::load_embedded_quest_state("troll-sabotage-rule")
        .map_err(|error| format!("{error:?}"))?;
    let jump = state
        .catalogue()
        .transition(&jump.key)
        .ok_or("jump transition")?;
    let run_up = state
        .catalogue()
        .transition("oteryn:quest-callback/troll-sabotage/jump-run-up")
        .ok_or("run-up transition")?;
    let [stamp] = run_up.effects.as_slice() else {
        return Err("run-up stamp".into());
    };
    let [check] = jump.effects.as_slice() else {
        return Err("jump clock check".into());
    };
    assert_eq!(stamp.track, check.track);
    assert!(matches!(
        stamp.effect,
        QuestEffectKind::SetNowWithBinding { .. }
    ));
    assert_eq!(check.effect, QuestEffectKind::Add(0));
    assert!(!check.from.holds(0, 100));
    assert!(!check.from.holds(101, 100));
    assert!(check.from.holds(100, 100));
    assert!(check.from.holds(100, 101));
    assert!(!check.from.holds(100, 102));
    Ok(())
}

#[cfg(test)]
#[test]
fn troll_sabotage_step_requirements_reject_malformed_content() -> Result<(), String> {
    let rows = load()?;
    let jump = rows
        .iter()
        .find(|c| c.key.ends_with("troll-sabotage/jump-south"))
        .ok_or("south jump")?;
    let mut row = serde_json::to_value(jump).map_err(|error| error.to_string())?;
    let parse_row = |row| parse(&serde_json::json!({"schema": 1, "callbacks": [row]}).to_string());
    assert!(parse_row(row.clone()).is_ok());
    row["step_requirements"]["equipped"]["items"] = serde_json::json!([]);
    assert!(parse_row(row).is_err());

    let mut use_callback = jump.clone();
    use_callback.trigger = Trigger::Use;
    assert!(
        parse_row(serde_json::to_value(use_callback).map_err(|error| error.to_string())?).is_err()
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn q115_pits_routes_keep_distinct_throne_writes_and_read_only_gates() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("q115")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let by_name = |name: &str| {
        callbacks
            .iter()
            .find(|row| row.key == format!("oteryn:quest-callback/q115/pits-{name}"))
            .ok_or_else(|| name.to_owned())
    };
    for throne in [
        "infernatil",
        "tafariel",
        "verminor",
        "apocalypse",
        "bazir",
        "ashfalor",
        "pumin",
    ] {
        let absorbed = by_name(&format!("throne-{throne}"))?;
        let gate = by_name(&format!("check-{throne}"))?;
        assert!(gate.is_read_only());
        assert_eq!(gate.storage[0].track, absorbed.storage[0].track);
        assert_eq!(gate.storage[0].minimum, absorbed.storage[0].set);
    }
    let trap = by_name("second-trap")?;
    let mut invalid = trap.clone();
    invalid
        .effects
        .timed_obstruction
        .as_mut()
        .ok_or("obstruction")?
        .position = trap.teleport.ok_or("landing")?;
    assert!(!effects::valid(&invalid));
    invalid = trap.clone();
    invalid.trigger = Trigger::Use;
    assert!(!effects::valid(&invalid));
    Ok(())
}

#[cfg(test)]
#[test]
fn roshamuul_journey_registers_physical_participants_and_world_gates() -> Result<(), String> {
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let registry = load_for(catalogue)?;
    for track in [
        "bone",
        "chalk",
        "chalk-cave",
        "complete",
        "deliveries",
        "gravel",
        "plateau-mark",
        "resonance",
        "traverse",
        "wall",
    ] {
        let progress = catalogue
            .track(&format!("oteryn:quest-progress/roshamuul/{track}"))
            .ok_or_else(|| format!("missing Roshamuul track {track}"))?;
        assert_eq!(progress.initial, 0);
    }
    let roshamuul = |name| {
        registry
            .iter()
            .find(|c| c.key == format!("oteryn:quest-callback/roshamuul-{name}"))
            .ok_or_else(|| format!("missing Roshamuul callback {name}"))
    };
    let gravel = roshamuul("gather-gravel-1")?;
    let bucket = gravel.item_on_target.as_ref().ok_or("bucket")?;
    assert!(bucket.selected_instance);
    assert_eq!(bucket.source_fluid_subtype, Some(0));
    let mortar = roshamuul("handover-mortar")?;
    assert_eq!(
        cooperative_contribution(&mortar.key),
        Some(("roshamuul", 0))
    );
    assert_eq!(
        mortar
            .item_on_target
            .as_ref()
            .and_then(|input| input.replacement.as_deref()),
        Some("oteryn:item.tibia.i2873")
    );
    let upper = roshamuul("upper-passage")?;
    assert_eq!(
        world_change_requirement(&upper.key),
        Some(("roshamuul", Some(3)))
    );
    assert!(primary_transition(upper)?.completes);
    Ok(())
}

#[cfg(test)]
mod dream_warden_tests {
    #[test]
    fn q115_world_witnesses_bind_to_the_shared_quest_owner() -> Result<(), String> {
        let rows = super::load()?;
        let ours = rows
            .iter()
            .filter(|row| row.key.starts_with("oteryn:quest-callback/authored-q115-"))
            .collect::<Vec<_>>();
        assert_eq!(ours.len(), 12);
        assert!(
            ours.iter()
                .all(|row| row.quest == "oteryn:quest.roshamuul_quest")
        );
        assert_eq!(
            ours.iter()
                .filter(|row| row.key.contains("/authored-q115-trace-")
                    && row
                        .item_reward()
                        .as_ref()
                        .is_some_and(|reward| reward.item == "oteryn:item.tibia.i20047"))
                .count(),
            3
        );
        assert_eq!(
            ours.iter()
                .filter(|row| row.key.contains("/authored-q115-face-")
                    && row
                        .item_on_target
                        .as_ref()
                        .is_some_and(|rule| !rule.reusable))
                .count(),
            3
        );
        Ok(())
    }
}

#[cfg(test)]
mod inquisition_ward_tests {
    use super::*;

    #[test]
    fn inquisition_ward_content_loads_with_fenced_progress_and_reward() -> Result<(), String> {
        let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let prior = crate::quest::published_quest_pins::hash(
            b"072963573a04f538f1746de44e9e5f812079490e7dfbaab32ada96ab9a5717d8",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(
                catalogue.catalogue(),
                "oteryn:quest.the_inquisition_quest",
                &prior,
            )
            .is_some()
        );
        let active = load_for(catalogue.catalogue())?;
        let ward = active
            .iter()
            .find(|callback| callback.selector.unique == Some(2168))
            .ok_or("brothers' exit")?;
        let gate = ward.effects.combat_gate.as_ref().ok_or("combat gate")?;
        assert_eq!(
            gate.members
                .iter()
                .map(|member| member.creature.as_str())
                .collect::<Vec<_>>(),
            ["oteryn:creature.latrivan", "oteryn:creature.golgordan"]
        );
        assert_eq!(gate.window_ms, 600_000);
        assert_eq!(combat_gates().len(), 6);
        let transition = catalogue
            .catalogue()
            .transition(&ward.key)
            .ok_or("ward transition")?;
        assert_eq!(transition.effects[0].track, ward.storage[0].track);
        assert!(ward.storage[0].at_least);
        let rewards = active
            .iter()
            .filter(|c| {
                c.key
                    .starts_with("oteryn:quest-callback/inquisition-reward-")
            })
            .collect::<Vec<_>>();
        assert_eq!(rewards.len(), 10);
        assert!(
            rewards
                .iter()
                .all(|c| c.completes && c.storage[0] == rewards[0].storage[0])
        );
        Ok(())
    }
}
