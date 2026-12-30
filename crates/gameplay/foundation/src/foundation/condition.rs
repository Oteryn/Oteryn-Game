//! COND-1a (`CONDITIONS0-ACTOR-CONDITIONS-V1` §3, §3.1, §3.4, §6.1): the per-actor
//! `ConditionInstance` store, its transitions, admission and the tick schedule. Dispel and
//! the mana shield split (§3.3) and the channel handover (§6.2) follow in COND-1b.
//! Cleanse (§5) prepares one deterministic removal and retains its conflict-key immunity in this
//! same store. Actor composition must commit and replay the retained plan under its own fence.
//!
//! The store is pure runtime-actor-local state owned by the Channel runtime. It never commits
//! damage: a due damage tick comes out as a typed [`ConditionTick`] that the owner turns into one
//! Effect Plan (COND-1b). Values come from content through [`ConditionDefinition`]; code owns only
//! the families, conflict keys and policies. Every draw is one `oteryn_simulation_determinism`
//! decision bound to the caller's `(GameplayDecisionRoot, DecisionOccurrenceId)`.

#[path = "condition_historical_source.rs"]
mod historical_source;
pub use historical_source::ConditionHistoricalSource;

struct TickClock {
    now: u64,
    pass_at: u64,
}

impl From<u64> for TickClock {
    fn from(now: u64) -> Self {
        Self { now, pass_at: now }
    }
}

enum TickSelection<'a, S> {
    All,
    SourceApplication(&'a dyn Fn(&ConditionProvenance<S>) -> bool),
    SpellRegeneration(&'a str),
}

use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

fn valid_atom(value: &str) -> bool {
    !value.is_empty()
        && value.is_ascii()
        && value.len() <= 4_096
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'.' | b'_' | b'-' | b'/')
        })
}

#[cfg(test)]
#[path = "condition_agony_ramp_tests.rs"]
mod agony_ramp_tests;

#[path = "condition_persistence.rs"]
mod persistence;

#[path = "condition_status.rs"]
mod status;

#[path = "condition_spell.rs"]
mod spell;
pub use spell::{SkillAdjustments, SpellSpeedError};
#[path = "damage_schedule.rs"]
mod damage_schedule;
use damage_schedule::DamageCursor;
pub use damage_schedule::{DamageSchedule, DamageSegment};

/// `COND0-RL-01`: instances per actor (§3.5: 29 exhaustive keys and headroom for three).
pub const COND0_RL_01_INSTANCES_PER_ACTOR: usize = 32;
/// `COND0-RL-02`: minimum tick interval, in milliseconds.
pub const COND0_RL_02_MIN_TICK_INTERVAL_MS: u32 = 1_000;
/// `COND0-RL-03`: damage ticks per actor per simulation tick. The store also counts regeneration
/// ticks against it, so a catch-up of any tick kind is bounded per pass (`RUN_EACH_BOUNDED`).
pub const COND0_RL_03_DAMAGE_TICKS_PER_SIM_TICK: usize = 4;
/// Crystal foods.lua:145: a meal that reaches this threshold while fed is refused.
pub const FOOD_REGENERATION_CAP_MS: u32 = 1_200_000;
/// §3: paralysis never takes speed below this.
pub const PARALYSIS_SPEED_FLOOR: i64 = 40;

pub const COND_SPEED_DRAW: &str = "oteryn.condition.speed_draw.v1";
pub const COND_DOT_TOTAL_DRAW: &str = "oteryn.condition.dot_total_draw.v1";
pub const COND_CLEANSE_PICK: &str = "oteryn.condition.cleanse_pick.v1";
/// CONDITIONS-0 §5: immunity to the removed conflict key.
pub const CLEANSE_IMMUNITY_MS: u32 = 11_000;

const MICROS_PER_MS: u64 = 1_000;

use oteryn_gameplay_domain::domain::condition::attributes::AttributeModifiers;
use oteryn_gameplay_domain::domain::condition::{
    ConditionGate, ConditionRefusal, ConditionType, ConditionValues, ConflictKey, DotElement,
    DotSequenceStep, FOOD_REGENERATION_MAX_DURATION_MS, MAX_DOT_SEQUENCE_STEPS, SpeedRange,
    StatusKind,
};
#[cfg(test)]
use oteryn_gameplay_domain::domain::condition::{ExactSpeedRatio, RationalSpeedRange};

/// Crystal's CONDITION_ATTRIBUTES/COMBAT/subID0 is one mutation slot, whether its
/// native value carries combat attributes or flat skills (PR #2782 Q9).
/// creature.cpp:1409-1416; condition.cpp:436-447,552-592. Typed reads stay distinct.
const fn shared_mutation_slot(key: ConflictKey) -> ConflictKey {
    match key {
        ConflictKey::SpellSkills(0) => ConflictKey::Attributes,
        _ => key,
    }
}

/// An item appearance retains the exact activated Item identity and generation.
/// These historical selection bytes do not grant an Outfit unlock or ownership.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemporaryItemAppearance {
    definition_key: String,
    revision_ref: String,
    artifact_digest: [u8; 32],
}
impl TemporaryItemAppearance {
    pub fn definition_key(&self) -> &str {
        &self.definition_key
    }
    pub fn revision_ref(&self) -> &str {
        &self.revision_ref
    }
    pub fn artifact_digest(&self) -> [u8; 32] {
        self.artifact_digest
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemporaryDisplayedAppearance<'a> {
    Outfit(&'a crate::domain::appearance::AppearanceSelection<String>),
    Item(&'a TemporaryItemAppearance),
}

/// A versioned `ConditionDefinition` (GAME-ABILITY-01), built by the content loader.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionDefinition {
    key: String,
    revision: u32,
    values: ConditionValues,
    damage_schedule: Option<DamageSchedule>,
    appearance_selection: Option<crate::domain::appearance::AppearanceSelection<String>>,
    item_appearance: Option<TemporaryItemAppearance>,
    permanent_outfit: bool,
}

impl ConditionDefinition {
    /// `None` for an invalid key, a tick interval under `COND0-RL-02`, a zero duration or
    /// amount, or an inverted damage range.
    pub fn new(key: &str, revision: u32, values: ConditionValues) -> Option<Self> {
        let interval_ok = |ms: u32| ms >= COND0_RL_02_MIN_TICK_INTERVAL_MS;
        let valid = valid_atom(key)
            && match values {
                ConditionValues::DamageSchedule { .. } => false,
                ConditionValues::TimedStatus { duration_ms, .. }
                | ConditionValues::Gate { duration_ms, .. } => duration_ms > 0,
                ConditionValues::SourceAttributes {
                    modifiers,
                    duration_ms,
                } => modifiers.valid() && duration_ms > 0,
                ConditionValues::RationalSpeed {
                    range, duration_ms, ..
                } => range.valid() && duration_ms > 0,
                ConditionValues::Speed { duration_ms, .. }
                | ConditionValues::ManaShield { duration_ms }
                | ConditionValues::Light { duration_ms, .. }
                | ConditionValues::SpellLight { duration_ms, .. }
                | ConditionValues::Invisible { duration_ms }
                | ConditionValues::ItemOutfit { duration_ms }
                | ConditionValues::Outfit { duration_ms, .. } => duration_ms > 0,
                ConditionValues::SpellSkills {
                    duration_ms,
                    sub_id,
                    magic_level,
                    fist,
                    melee,
                    distance,
                    shielding,
                } => {
                    duration_ms > 0
                        && sub_id <= 3
                        && [magic_level, fist, melee, distance, shielding]
                            .iter()
                            .all(|v| (-65535..=65535).contains(v))
                }
                ConditionValues::IntenseHex {
                    duration_ms,
                    damage_dealt_percent,
                    healing_received_percent,
                } => {
                    duration_ms > 0
                        && (1..=100).contains(&damage_dealt_percent)
                        && (1..=100).contains(&healing_received_percent)
                }
                ConditionValues::Attributes {
                    duration_ms,
                    critical_chance_percent,
                    incoming_reduction_percent,
                    ..
                } => {
                    duration_ms > 0
                        && critical_chance_percent <= 100
                        && incoming_reduction_percent <= 100
                }
                ConditionValues::SpellRegeneration {
                    duration_ms,
                    health_gain,
                    health_interval_ms,
                    mana_gain,
                    mana_interval_ms,
                    sub_id,
                } => {
                    // The source callbacks use the same canonical regeneration
                    // condition with sub-ID 88888 and integral gain zero. It is
                    // a shared lifetime marker; the scripted heal is separate.
                    let source_marker = sub_id == 88_888 && health_gain == 0 && mana_gain == 0;
                    duration_ms > 0
                        && (source_marker || (sub_id <= 1 && (health_gain > 0 || mana_gain > 0)))
                        && interval_ok(health_interval_ms)
                        && interval_ok(mana_interval_ms)
                }
                ConditionValues::DamageOverTime {
                    total_min,
                    total_max,
                    per_tick,
                    interval_ms,
                    ..
                }
                | ConditionValues::Agony {
                    total_min,
                    total_max,
                    per_tick,
                    interval_ms,
                    ..
                } => {
                    total_min > 0
                        && total_min <= total_max
                        && per_tick > 0
                        && interval_ok(interval_ms)
                }
                ConditionValues::AgonyRamp {
                    start,
                    repetitions,
                    interval_ms,
                    ..
                } => start > 0 && repetitions > 0 && interval_ok(interval_ms),
                ConditionValues::DamageSequence { steps, len, .. } => {
                    let count = usize::from(len);
                    count > 0
                        && count <= MAX_DOT_SEQUENCE_STEPS
                        && steps[..count].iter().all(|s| {
                            s.amount > 0 && s.repetitions > 0 && interval_ok(s.interval_ms)
                        })
                        && steps[count..]
                            .iter()
                            .all(|s| *s == DotSequenceStep::default())
                        && sequence_total(&steps[..count]).is_some()
                        && sequence_duration(&steps[..count]).is_some()
                }
                ConditionValues::FoodRegeneration {
                    added_ms,
                    interval_ms,
                } => {
                    (1..=FOOD_REGENERATION_MAX_DURATION_MS).contains(&added_ms)
                        && interval_ok(interval_ms)
                }
                ConditionValues::Recovery {
                    duration_ms,
                    interval_ms,
                } => duration_ms > 0 && interval_ok(interval_ms),
            };
        valid.then(|| Self {
            key: key.to_owned(),
            revision,
            values,
            damage_schedule: None,
            appearance_selection: None,
            item_appearance: None,
            permanent_outfit: false,
        })
    }

    /// Crystal swimming.lua:1-3: an outfit with ticks -1 has no expiry deadline.
    pub fn new_permanent_outfit(key: &str, revision: u32, look_type: u32) -> Option<Self> {
        let mut definition = Self::new(
            key,
            revision,
            ConditionValues::Outfit {
                look_type,
                duration_ms: 1,
            },
        )?;
        definition.permanent_outfit = true;
        Some(definition)
    }

    /// Crystal bath_tub.lua:9-11: ticks -1 with lookTypeEx is a permanent Item outfit.
    /// The caller must attach the qualified Item with `with_item_appearance`.
    pub fn new_permanent_item_outfit(key: &str, revision: u32) -> Option<Self> {
        let mut definition = Self::new(
            key,
            revision,
            ConditionValues::ItemOutfit { duration_ms: 1 },
        )?;
        definition.permanent_outfit = true;
        Some(definition)
    }

    pub fn new_damage_schedule(
        key: &str,
        revision: u32,
        element: DotElement,
        schedule: DamageSchedule,
    ) -> Option<Self> {
        (valid_atom(key) && revision > 0 && schedule.validate()).then(|| Self {
            key: key.to_owned(),
            revision,
            values: ConditionValues::DamageSchedule { element },
            damage_schedule: Some(schedule),
            appearance_selection: None,
            item_appearance: None,
            permanent_outfit: false,
        })
    }

    /// The caller resolves and qualifies this appearance against the active content pin.
    pub fn with_appearance(
        mut self,
        selection: crate::domain::appearance::AppearanceSelection<String>,
    ) -> Option<Self> {
        if !matches!(self.values, ConditionValues::Outfit { .. }) || selection.outfit_key.is_empty()
        {
            return None;
        }
        self.appearance_selection = Some(selection);
        Some(self)
    }

    /// The owner resolves this exact production Item in the independently
    /// active artifact before constructing and before applying this definition.
    pub fn with_item_appearance(
        mut self,
        key: &str,
        revision: &str,
        digest: [u8; 32],
    ) -> Option<Self> {
        if !matches!(self.values, ConditionValues::ItemOutfit { .. })
            || !valid_atom(key)
            || !valid_atom(revision)
            || digest == [0; 32]
        {
            return None;
        }
        self.item_appearance = Some(TemporaryItemAppearance {
            definition_key: key.into(),
            revision_ref: revision.into(),
            artifact_digest: digest,
        });
        Some(self)
    }
    pub fn source_appearance_selection(
        &self,
    ) -> Option<&crate::domain::appearance::AppearanceSelection<String>> {
        self.appearance_selection.as_ref()
    }
    pub fn source_item_appearance(&self) -> Option<&TemporaryItemAppearance> {
        self.item_appearance.as_ref()
    }
    pub fn source_damage_schedule(&self) -> Option<&DamageSchedule> {
        self.damage_schedule.as_ref()
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub const fn revision(&self) -> u32 {
        self.revision
    }

    pub const fn values(&self) -> ConditionValues {
        self.values
    }

    pub fn is_negative(&self) -> bool {
        match self.values {
            ConditionValues::SourceAttributes { modifiers, .. } => modifiers.is_negative(),
            _ => self.condition_type().is_negative(),
        }
    }

    pub const fn condition_type(&self) -> ConditionType {
        match self.values {
            ConditionValues::TimedStatus { kind, .. } => ConditionType::Status(kind),
            ConditionValues::SourceAttributes { .. } => ConditionType::Attributes,
            ConditionValues::Speed {
                paralysis: true, ..
            }
            | ConditionValues::RationalSpeed {
                paralysis: true, ..
            } => ConditionType::Paralysis,
            ConditionValues::Speed { .. } | ConditionValues::RationalSpeed { .. } => {
                ConditionType::Haste
            }
            ConditionValues::DamageOverTime { element, .. }
            | ConditionValues::DamageSchedule { element } => ConditionType::DamageOverTime(element),
            ConditionValues::DamageSequence { element, .. } => {
                ConditionType::DamageOverTime(element)
            }
            ConditionValues::AgonyRamp { .. } => ConditionType::Agony,
            ConditionValues::FoodRegeneration { .. } => ConditionType::FoodRegeneration,
            ConditionValues::Recovery { .. }
            | ConditionValues::SpellRegeneration { sub_id: 0, .. } => ConditionType::Recovery,
            ConditionValues::SpellRegeneration { sub_id, .. } => {
                ConditionType::SpellRegeneration(sub_id)
            }
            ConditionValues::ManaShield { .. } => ConditionType::ManaShield,
            ConditionValues::Light { .. } | ConditionValues::SpellLight { .. } => {
                ConditionType::Light
            }
            ConditionValues::Attributes { .. } => ConditionType::Attributes,
            ConditionValues::IntenseHex { .. } => ConditionType::IntenseHex,
            ConditionValues::SpellSkills { sub_id, .. } => ConditionType::SpellSkills(sub_id),
            ConditionValues::Invisible { .. } => ConditionType::Invisible,
            ConditionValues::Outfit { .. } | ConditionValues::ItemOutfit { .. } => {
                ConditionType::Outfit
            }
            ConditionValues::Gate { gate, .. } => ConditionType::Gate(gate),
            ConditionValues::Agony { .. } => ConditionType::Agony,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ConditionSourceKind {
    Creature,
    Player,
    /// A field on the ground: its damage over time always replaces (§3.1).
    Field,
    /// The actor's own use of an item or spell (food, potion, self spell).
    SelfUse,
    /// A logout snapshot restored without attacker authority. Ordinary application refuses it.
    Restored,
}

/// §3.2: provenance frozen at application. `S` is the owner's source actor identity; the owner
/// looks it up again at each tick.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionProvenance<S> {
    /// Frozen display/identity facts, never a source or authority grant. At most
    /// COND0_RL_01_INSTANCES_PER_ACTOR (32) bounded records can exist per actor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub historical_source: Option<ConditionHistoricalSource>,
    pub source: Option<S>,
    pub source_kind: ConditionSourceKind,
    pub definition_key: String,
    pub definition_revision: u32,
    /// Historical application lineage, never refreshed from a tick command.
    pub lineage: Option<ConditionLineage>,
}
impl<S> ConditionProvenance<S> {
    /// A restored condition has no attacker or retained attack authority. Its
    /// target still requires the current actor/session fence at every damage write.
    pub fn is_unattributed(&self) -> bool {
        self.source_kind == ConditionSourceKind::Restored && self.has_no_attacker()
    }

    /// Source-free damage an actor inflicted on itself through its own item or spell.
    pub fn is_self_inflicted(&self) -> bool {
        self.source_kind == ConditionSourceKind::SelfUse && self.has_no_attacker()
    }

    fn has_no_attacker(&self) -> bool {
        self.source.is_none() && self.lineage.is_none() && self.historical_source.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionLineage {
    pub source_character: [u8; 16],
    pub source_session: [u8; 16],
    pub source_lease_generation: u64,
    pub source_actor_placement: [u8; 16],
    pub source_scope_generation: u64,
    pub source_content_digest: [u8; 32],
    pub source_catalog_digest: [u8; 32],
    /// Real original creation command, not a manufactured periodic command.
    pub source_creation_command: u64,
}

/// Crystal condition.cpp:1287-1298 retains independent regeneration accumulators
/// when COMBAT/type/subid matches. Ages survive the normal snapshot clock rebase.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RegenerationPhase {
    health_last_age_us: u64,
    mana_last_age_us: u64,
    #[serde(default)]
    health_blocked: bool,
    #[serde(default)]
    mana_blocked: bool,
}

/// One live instance of a definition on one actor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionInstance<S> {
    definition: ConditionDefinition,
    provenance: ConditionProvenance<S>,
    sequence: u32,
    /// Semantic time (µs) at which a timed instance ends; `None` for damage over time, which ends
    /// when its total is used up.
    ends_at: Option<u64>,
    /// The next tick's semantic time (µs), for ticking families.
    next_tick_at: Option<u64>,
    /// The application time of a non-`delayed` damage over time whose first tick is not dealt yet
    /// (§3.1); it runs through `take_due` under the same budget as every other tick.
    immediate_due: Option<u64>,
    started_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    regeneration_phase: Option<RegenerationPhase>,
    /// Online age retained when a logout snapshot is rebased onto a fresh process clock.
    elapsed_before_start: u64,
    /// Overdue timers retain their logical order when a new clock cannot represent the past.
    tick_debt_us: u64,
    immediate_debt_us: u64,
    /// The remaining damage total of a damage over time.
    remaining_total: u32,
    scheduled_damage: Option<DamageCursor>,
    sequence_step: u8,
    sequence_repetition: u32,
    /// The speed delta fixed at application.
    speed_delta: i64,
    speed_base: u16,
    mana_shield_capacity: u32,
    mana_shield_remaining: u32,
    /// Crystal condition.cpp:827-846 saves additive changes at application. Removal
    /// drops this exact change even when the other independent buff family has expired.
    buff_delta: ConditionBuffDelta,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionBuffDelta {
    pub damage_dealt: i32,
    pub healing_received: i32,
}

fn source_buff_delta(base: i32, percent: u32) -> Result<i32, ConditionRefusal> {
    let percent = i32::try_from(percent).map_err(|_| ConditionRefusal::ArithmeticBounds)?;
    let delta = (base as f32 * ((percent as f32 - 100.0) / 100.0)).trunc();
    if !delta.is_finite()
        || f64::from(delta) < f64::from(i32::MIN)
        || f64::from(delta) > f64::from(i32::MAX)
    {
        return Err(ConditionRefusal::ArithmeticBounds);
    }
    Ok(delta as i32)
}

impl<S> ConditionInstance<S> {
    /// Legacy snapshots lack the separate accumulators. Their existing next
    /// logical tick and original intervals recover the last processed pulse.
    fn regeneration_phase_at_next_tick(&self) -> Option<RegenerationPhase> {
        if let Some(phase) = self.regeneration_phase {
            return Some(phase);
        }
        let (h, m) = match self.definition.values {
            ConditionValues::SpellRegeneration {
                health_interval_ms,
                mana_interval_ms,
                ..
            } => (health_interval_ms, mana_interval_ms),
            ConditionValues::Recovery { interval_ms, .. } => (interval_ms, interval_ms),
            _ => return None,
        };
        let age = self
            .age_at(self.next_tick_at?)
            .saturating_sub(self.tick_debt_us);
        let last = |interval: u32| {
            let interval = u64::from(interval) * MICROS_PER_MS;
            let quotient = age / interval;
            if age.is_multiple_of(interval) {
                quotient.saturating_sub(1) * interval
            } else {
                quotient * interval
            }
        };
        Some(RegenerationPhase {
            health_last_age_us: last(h),
            mana_last_age_us: last(m),
            health_blocked: false,
            mana_blocked: false,
        })
    }
    fn non_ticking_ends_at(&self) -> Option<u64> {
        matches!(
            self.definition.values,
            ConditionValues::TimedStatus { .. }
                | ConditionValues::Gate { .. }
                | ConditionValues::SourceAttributes { .. }
                | ConditionValues::SpellLight { .. }
                | ConditionValues::SpellSkills { .. }
                | ConditionValues::Invisible { .. }
                | ConditionValues::Outfit { .. }
                | ConditionValues::ItemOutfit { .. }
                | ConditionValues::Attributes { .. }
                | ConditionValues::IntenseHex { .. }
                | ConditionValues::RationalSpeed { .. }
                | ConditionValues::Speed { .. }
                | ConditionValues::Light { .. }
                | ConditionValues::ManaShield { .. }
                | ConditionValues::SpellRegeneration {
                    health_gain: 0,
                    mana_gain: 0,
                    ..
                }
        )
        .then_some(self.ends_at)
        .flatten()
    }

    fn age_at(&self, now: u64) -> u64 {
        self.elapsed_before_start
            .saturating_add(now.saturating_sub(self.started_at))
    }

    pub const fn definition(&self) -> &ConditionDefinition {
        &self.definition
    }

    pub const fn provenance(&self) -> &ConditionProvenance<S> {
        &self.provenance
    }

    pub const fn started_at(&self) -> u64 {
        self.started_at
    }

    pub const fn sequence(&self) -> u32 {
        self.sequence
    }

    pub const fn application_base_speed(&self) -> u16 {
        self.speed_base
    }

    pub const fn speed_delta(&self) -> i64 {
        self.speed_delta
    }

    /// Remaining lifetime of the actual instance, for a source-qualified native
    /// snapshot. `-1` represents the owner's infinite instance; expired is zero.
    pub fn remaining_duration_ms(&self, now: u64) -> Option<i32> {
        match self.ends_at {
            None => Some(-1),
            Some(end) => i32::try_from(end.saturating_sub(now) / MICROS_PER_MS).ok(),
        }
    }

    pub const fn remaining_total(&self) -> u32 {
        self.remaining_total
    }

    /// `(remaining, capacity)` of a mana shield (§3.3).
    pub const fn mana_shield(&self) -> (u32, u32) {
        (self.mana_shield_remaining, self.mana_shield_capacity)
    }

    /// §3: the light level decays linearly over the duration.
    pub fn light_level(&self, now: u64) -> u8 {
        let (ConditionValues::Light { level, .. }, Some(ends_at)) =
            (self.definition.values, self.ends_at)
        else {
            return 0;
        };
        let total = ends_at
            .saturating_sub(self.started_at)
            .saturating_add(self.elapsed_before_start)
            .max(1);
        let left = ends_at.saturating_sub(now);
        u8::try_from(u64::from(level) * left / total).unwrap_or(level)
    }

    fn remaining_at(&self, now: u64) -> u64 {
        self.ends_at.map_or(0, |end| end.saturating_sub(now))
    }
}

/// The owner facts read with an application, in the same work item.
#[derive(Clone, Copy)]
pub struct ApplicationFacts<'a> {
    pub now: u64,
    /// The target's base speed, for a `SPEED` definition.
    pub base_speed: u16,
    /// The mana shield capacity from the content formula, at most maximum mana (§3.3).
    pub mana_shield_capacity: u32,
    /// §6.1 PvE re-entry protection: the target, or the applying player, is in its window.
    pub target_reentry_protected: bool,
    pub source_reentry_protected: bool,
    pub target_is_player: bool,
    pub decision_root: &'a GameplayDecisionRoot,
    pub occurrence: DecisionOccurrenceId,
}

/// A committed application. A damage over time that is not `delayed` has its first tick due at
/// once: the owner's `take_due` pass in the same simulation tick deals it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    pub sequence: u32,
    pub replaced: bool,
}

/// A due tick, in the §3.4 order `(due, actor, sequence)`. It carries the instance's frozen
/// provenance (§3.2), so the owner can build its Effect Plan even when this was the last tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionTick<S> {
    pub due: u64,
    pub sequence: u32,
    pub kind: TickKind,
    pub provenance: ConditionProvenance<S>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickKind {
    /// One damage occurrence (§3.2); only non-permitted elements are refused in a
    /// protection zone. Every PZ tick is still used up (NIGHT-W1 #1).
    Damage {
        element: DotElement,
        amount: u32,
        refused: bool,
    },
    /// One §3.5 `agony` occurrence: undefined element, not absorbed by the mana shield;
    /// permitted and used up even in a protection zone (NIGHT-W1 #1).
    Agony { amount: u32, refused: bool },
    /// A regeneration tick (FOOD-REGEN-1, Recovery); `suppressed` regenerates nothing.
    Regeneration { key: ConflictKey, suppressed: bool },
    SpellRegeneration {
        health_gain: u32,
        mana_gain: u32,
        suppressed: bool,
    },
}

/// The owner facts read with a tick pass, in the same work item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickFacts {
    pub in_protection_zone: bool,
    /// The element of a field the actor stands on: ticks of that element are not used up.
    pub standing_on_field: Option<DotElement>,
}

/// Crystal creatures_definitions.hpp547-551 / condition.cpp1330-1396.
/// The actor owner supplies its qualified native daily-reward streak.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegenerationPzRewards {
    health: u8,
    mana: u8,
}
impl RegenerationPzRewards {
    pub const fn from_qualified_streak(streak: u32) -> Self {
        Self {
            health: if streak >= 5 {
                2
            } else if streak >= 2 {
                1
            } else {
                0
            },
            mana: if streak >= 6 {
                2
            } else if streak >= 3 {
                1
            } else {
                0
            },
        }
    }
}

/// Frozen removal chosen before commit. The actor owner retains this exact plan for replay;
/// it must never reselect from changed conditions for the same occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleansePlan {
    sequence: u32,
    key: ConflictKey,
    immune_until: u64,
}

impl CleansePlan {
    #[cfg(any(test, feature = "test-support"))]
    pub const fn conflict_key(self) -> ConflictKey {
        self.key
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CleanseImmunity {
    key: ConflictKey,
    until: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OutfitOverlay {
    starts_at: u64,
    ends_at: u64,
    look_type: u32,
    appearance: crate::domain::appearance::AppearanceSelection<String>,
}

/// The per-actor store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionStore<S> {
    /// Sorted by sequence.
    instances: Vec<ConditionInstance<S>>,
    /// A scripted visual override with its own deadline and no logout persistence.
    outfit_overlay: Option<Box<OutfitOverlay>>,
    /// At most one immunity per closed conflict key; actor movement retains this same store.
    cleanse_immunities: Vec<CleanseImmunity>,
    /// EQUIP-0 §4: ephemeral equipped suppressions, retained when death clears instances.
    suppressed: std::collections::BTreeSet<ConditionType>,
    swimming: bool,
    next_sequence: u32,
    /// The simulation tick (its semantic time) of the current pass and the ticks it has dealt.
    pass_at: u64,
    pass_ticks: usize,
    /// ATTACK-0 §4 (as amended by #2106): the semantic time of the latest `pacified`
    /// application, kept past its expiry so the attack owner clears a target held across it.
    pacified_applied_at: Option<u64>,
}

impl<S> Default for ConditionStore<S> {
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            outfit_overlay: None,
            cleanse_immunities: Vec::new(),
            suppressed: std::collections::BTreeSet::new(),
            swimming: false,
            next_sequence: 0,
            pass_at: 0,
            pass_ticks: 0,
            pacified_applied_at: None,
        }
    }
}

impl<S: Clone> ConditionStore<S> {
    /// The existing condition owner freezes descriptive source facts atomically
    /// with the accepted application. Rejected/replaced/expired conditions keep
    /// their normal semantics; this evidence grants no liveness or combat rights.
    #[allow(
        clippy::too_many_arguments,
        reason = "existing apply inputs plus bounded descriptive provenance"
    )]
    pub fn apply_with_historical_source(
        &mut self,
        definition: &ConditionDefinition,
        source: Option<S>,
        source_kind: ConditionSourceKind,
        immunities: &[ConditionType],
        facts: &ApplicationFacts<'_>,
        historical: &ConditionHistoricalSource,
    ) -> Result<Applied, ConditionRefusal> {
        if source_kind != ConditionSourceKind::Creature || source.is_none() || !historical.valid() {
            return Err(ConditionRefusal::ArithmeticBounds);
        }
        let mut staged = self.clone();
        let applied = staged.apply(definition, source, source_kind, immunities, facts)?;
        let instance = staged
            .instances
            .iter_mut()
            .find(|i| i.sequence == applied.sequence)
            .ok_or(ConditionRefusal::ArithmeticBounds)?;
        instance.provenance.historical_source = Some(historical.clone());
        *self = staged;
        Ok(applied)
    }

    /// The real application owner supplies historical field receipt lineage.
    /// Primitive lineage data is evidence only; it never grants tick authority.
    pub fn apply_with_lineage(
        &mut self,
        definition: &ConditionDefinition,
        source: Option<S>,
        source_kind: ConditionSourceKind,
        immunities: &[ConditionType],
        facts: &ApplicationFacts<'_>,
        lineage: &ConditionLineage,
    ) -> Result<Applied, ConditionRefusal> {
        if lineage.source_lease_generation == 0
            || lineage.source_scope_generation == 0
            || lineage.source_creation_command == 0
            || lineage.source_character == [0; 16]
            || lineage.source_session == [0; 16]
            || lineage.source_actor_placement == [0; 16]
            || lineage.source_content_digest == [0; 32]
            || lineage.source_catalog_digest == [0; 32]
        {
            return Err(ConditionRefusal::ArithmeticBounds);
        }
        let mut staged = self.clone();
        let applied = staged.apply(definition, source, source_kind, immunities, facts)?;
        let instance = staged
            .instances
            .iter_mut()
            .find(|i| i.sequence == applied.sequence)
            .ok_or(ConditionRefusal::ArithmeticBounds)?;
        instance.provenance.lineage = Some(lineage.clone());
        *self = staged;
        Ok(applied)
    }
    /// Empty store; fresh admission separately restores the durable condition snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_swimming(&mut self, swimming: bool) {
        self.swimming = swimming;
        if swimming {
            self.remove_type(ConditionType::Invisible);
            self.remove_type(ConditionType::Status(StatusKind::Invisible));
        }
    }

    pub fn is_swimming(&self) -> bool {
        self.swimming
    }

    /// Pure current-time view; expired status never remains effective before cleanup.
    pub fn has_status(&self, kind: StatusKind, now: u64) -> bool {
        self.get(ConflictKey::Status(kind))
            .is_some_and(|instance| instance.ends_at.is_some_and(|end| now < end))
    }

    /// Periodic turns consume ticks and retire expired instances and cleanse immunities.
    pub fn has_periodic_state(&self) -> bool {
        !self.instances.is_empty() || !self.cleanse_immunities.is_empty()
    }

    pub fn instances(&self) -> &[ConditionInstance<S>] {
        &self.instances
    }

    pub fn get(&self, key: ConflictKey) -> Option<&ConditionInstance<S>> {
        self.instances
            .iter()
            .find(|instance| instance.definition.condition_type().conflict_key() == key)
    }

    pub fn effective_attributes(&self, now: u64) -> AttributeModifiers {
        self.get(ConflictKey::Attributes)
            .and_then(|instance| {
                if instance.ends_at.is_some_and(|end| now >= end) {
                    return None;
                }
                match instance.definition.values {
                    ConditionValues::SourceAttributes { modifiers, .. } => Some(modifiers),
                    _ => None,
                }
            })
            .unwrap_or_default()
    }

    /// Exact application base and native fixed speed delta; expired instances have no effect,
    /// even before a tick/cleanup pass. This does not invent a saved Character speed fact.
    pub fn effective_speed(&self, now: u64) -> Option<(u16, i64)> {
        let instance = self.get(ConflictKey::Speed)?;
        if instance.ends_at.is_none_or(|end| now >= end) {
            return None;
        }
        Some((
            instance.speed_base,
            i64::from(instance.speed_base) + instance.speed_delta,
        ))
    }

    /// The effective `SPEED` delta, 0 without one.
    pub fn speed_delta(&self) -> i64 {
        self.get(ConflictKey::Speed)
            .map_or(0, |instance| instance.speed_delta)
    }

    /// A timed speed contribution ends at its exact deadline, even before owner cleanup.
    pub fn active_speed_delta(&self, now: u64) -> i64 {
        self.get(ConflictKey::Speed)
            .filter(|instance| instance.ends_at.is_none_or(|end| now < end))
            .map_or(0, |instance| instance.speed_delta)
    }

    /// Exact housekeeping deadline. Periodic damage/recovery debt remains owned
    /// exclusively by `take_due`; reading this value never advances either lane.
    pub fn next_non_ticking_expiry(&self) -> Option<u64> {
        self.instances
            .iter()
            .filter_map(ConditionInstance::non_ticking_ends_at)
            .chain(self.outfit_overlay.iter().map(|outfit| outfit.ends_at))
            .chain(
                self.cleanse_immunities
                    .iter()
                    .map(|immunity| immunity.until),
            )
            .min()
    }

    /// Owner-local expiry without executing or discarding any scheduled occurrence.
    /// DOT, food and recovery remain exclusively under `take_due`, including overdue ticks.
    pub fn expire_non_ticking(&mut self, now: u64) -> bool {
        let before = (self.instances.len(), self.cleanse_immunities.len());
        self.instances
            .retain(|instance| instance.non_ticking_ends_at().is_none_or(|end| now < end));
        self.cleanse_immunities
            .retain(|immunity| now < immunity.until);
        let outfit_expired = self.expire_outfit_overlay(now);
        outfit_expired || before != (self.instances.len(), self.cleanse_immunities.len())
    }

    /// Temporarily display a qualified outfit while any underlying condition keeps its timer.
    pub fn overlay_outfit(
        &mut self,
        look_type: u32,
        appearance: crate::domain::appearance::AppearanceSelection<String>,
        duration_ms: u32,
        now: u64,
    ) -> Result<(), ConditionRefusal> {
        if look_type == 0
            || appearance.outfit_key.is_empty()
            || duration_ms == 0
            || !self.accepts_time(now)
        {
            return Err(ConditionRefusal::ArithmeticBounds);
        }
        let ends_at = now
            .checked_add(u64::from(duration_ms) * MICROS_PER_MS)
            .ok_or(ConditionRefusal::TimeOverflow)?;
        self.outfit_overlay = Some(Box::new(OutfitOverlay {
            starts_at: now,
            ends_at,
            look_type,
            appearance,
        }));
        Ok(())
    }

    /// The last `by` microseconds before `now` passed while nobody could play: every running timer
    /// goes on where it stood. What began in that time stood still only since then.
    pub fn shift_held_time(&mut self, by: u64, now: u64) {
        for instance in &mut self.instances {
            let by = by.min(now.saturating_sub(instance.started_at));
            instance.started_at = instance.started_at.saturating_add(by);
            for at in [
                &mut instance.ends_at,
                &mut instance.next_tick_at,
                &mut instance.immediate_due,
            ]
            .into_iter()
            .flatten()
            {
                *at = at.saturating_add(by);
            }
        }
        for immunity in &mut self.cleanse_immunities {
            immunity.until = immunity.until.saturating_add(by);
        }
        if let Some(outfit) = &mut self.outfit_overlay {
            let by = by.min(now.saturating_sub(outfit.starts_at));
            outfit.starts_at = outfit.starts_at.saturating_add(by);
            outfit.ends_at = outfit.ends_at.saturating_add(by);
        }
    }

    fn expire_outfit_overlay(&mut self, now: u64) -> bool {
        if self
            .outfit_overlay
            .as_ref()
            .is_some_and(|outfit| now >= outfit.ends_at)
        {
            self.outfit_overlay = None;
            return true;
        }
        false
    }

    /// One application at admission (§3, §3.1, §6.1). The provenance is frozen here (§3.2): the
    /// definition key and revision are always those of `definition`, never a caller's copy.
    pub fn apply(
        &mut self,
        definition: &ConditionDefinition,
        source: Option<S>,
        source_kind: ConditionSourceKind,
        immunities: &[ConditionType],
        facts: &ApplicationFacts<'_>,
    ) -> Result<Applied, ConditionRefusal> {
        self.apply_with_external_damage_buff(definition, source, source_kind, immunities, facts, 0)
    }

    /// The same application owner, with the other real condition store's frozen additive
    /// damage buff. Swift's player state and the actor's canonical Hex slot are distinct
    /// existing stores; their current owners supply this observation in one work item.
    pub fn apply_with_external_damage_buff(
        &mut self,
        definition: &ConditionDefinition,
        source: Option<S>,
        source_kind: ConditionSourceKind,
        immunities: &[ConditionType],
        facts: &ApplicationFacts<'_>,
        external_damage_delta: i32,
    ) -> Result<Applied, ConditionRefusal> {
        self.apply_condition(
            definition,
            source,
            source_kind,
            immunities,
            facts,
            (external_damage_delta, false),
        )
    }

    /// Crystal fluid poison replaces the existing schedule while preserving its next tick.
    pub fn apply_forced_self_damage_schedule(
        &mut self,
        definition: &ConditionDefinition,
        facts: &ApplicationFacts<'_>,
    ) -> Result<Applied, ConditionRefusal> {
        if !matches!(definition.values, ConditionValues::DamageSchedule { .. }) {
            return Err(ConditionRefusal::ArithmeticBounds);
        }
        self.apply_condition(
            definition,
            None,
            ConditionSourceKind::SelfUse,
            &[],
            facts,
            (0, true),
        )
    }

    fn apply_condition(
        &mut self,
        definition: &ConditionDefinition,
        source: Option<S>,
        source_kind: ConditionSourceKind,
        immunities: &[ConditionType],
        facts: &ApplicationFacts<'_>,
        (external_damage_delta, force_schedule_update): (i32, bool),
    ) -> Result<Applied, ConditionRefusal> {
        let now = facts.now;
        if matches!(definition.values, ConditionValues::ItemOutfit { .. })
            && definition.item_appearance.is_none()
        {
            return Err(ConditionRefusal::ArithmeticBounds);
        }
        if source_kind == ConditionSourceKind::Restored {
            return Err(ConditionRefusal::ArithmeticBounds);
        }
        if now < self.pass_at || self.instances.iter().any(|v| v.started_at > now) {
            return Err(ConditionRefusal::ArithmeticBounds);
        }
        // Bound this definition's real duration/next interval before mutation.
        let bound_ms = match definition.values {
            ConditionValues::DamageSchedule { .. } => 0, // Source cursor application checks its first interval below; later advances use checked_add.
            ConditionValues::TimedStatus { duration_ms, .. }
            | ConditionValues::Gate { duration_ms, .. }
            | ConditionValues::SourceAttributes { duration_ms, .. }
            | ConditionValues::RationalSpeed { duration_ms, .. } => duration_ms,
            ConditionValues::AgonyRamp {
                repetitions,
                interval_ms,
                ..
            } => repetitions
                .checked_mul(interval_ms)
                .ok_or(ConditionRefusal::ArithmeticBounds)?,
            ConditionValues::DamageSequence { steps, len, .. } => {
                sequence_duration(&steps[..usize::from(len)])
                    .ok_or(ConditionRefusal::ArithmeticBounds)?
            }
            ConditionValues::Speed { duration_ms, .. }
            | ConditionValues::Recovery { duration_ms, .. }
            | ConditionValues::SpellRegeneration { duration_ms, .. }
            | ConditionValues::ManaShield { duration_ms }
            | ConditionValues::Light { duration_ms, .. }
            | ConditionValues::SpellLight { duration_ms, .. }
            | ConditionValues::Attributes { duration_ms, .. }
            | ConditionValues::IntenseHex { duration_ms, .. }
            | ConditionValues::SpellSkills { duration_ms, .. }
            | ConditionValues::Invisible { duration_ms }
            | ConditionValues::ItemOutfit { duration_ms }
            | ConditionValues::Outfit { duration_ms, .. } => duration_ms,
            ConditionValues::DamageOverTime { interval_ms, .. }
            | ConditionValues::Agony { interval_ms, .. } => interval_ms,
            ConditionValues::FoodRegeneration {
                added_ms,
                interval_ms,
            } => added_ms.max(interval_ms),
        };
        let bound_ms = if definition.permanent_outfit {
            0
        } else {
            bound_ms
        };
        now.checked_add(u64::from(bound_ms) * MICROS_PER_MS)
            .ok_or(ConditionRefusal::ArithmeticBounds)?;
        let condition_type = definition.condition_type();
        if self.swimming
            && matches!(
                condition_type,
                ConditionType::Invisible | ConditionType::Status(StatusKind::Invisible)
            )
        {
            return Err(ConditionRefusal::Immune);
        }
        let key = shared_mutation_slot(condition_type.conflict_key());
        let shared_type = match condition_type {
            ConditionType::Attributes => Some(ConditionType::SpellSkills(0)),
            ConditionType::SpellSkills(0) => Some(ConditionType::Attributes),
            _ => None,
        };
        let shared_blocked = shared_type
            .is_some_and(|kind| immunities.contains(&kind) || self.suppressed.contains(&kind));
        // §3.5: neither creature nor Cleanse immunity refuses `agony`.
        if condition_type != ConditionType::Agony
            && (immunities.contains(&condition_type)
                || self.suppressed.contains(&condition_type)
                || shared_blocked)
            || matches!(condition_type, ConditionType::SpellSkills(_))
                && immunities.contains(&ConditionType::Attributes)
            || matches!(condition_type, ConditionType::SpellRegeneration(_))
                && immunities.contains(&ConditionType::Recovery)
            || condition_type != ConditionType::Agony
                && self.cleanse_immunity_remaining(key, now) > 0
        {
            return Err(ConditionRefusal::Immune);
        }
        let pve_source_blocked = source_kind == ConditionSourceKind::Player
            && facts.source_reentry_protected
            && !facts.target_is_player;
        let pve_target_blocked =
            source_kind == ConditionSourceKind::Creature && facts.target_reentry_protected;
        if pve_source_blocked || pve_target_blocked {
            return Err(ConditionRefusal::ReentryProtected);
        }
        let current = self.instances.iter().position(|instance| {
            shared_mutation_slot(instance.definition.condition_type().conflict_key()) == key
        });
        if current.is_none() && self.instances.len() >= COND0_RL_01_INSTANCES_PER_ACTOR {
            return Err(ConditionRefusal::InstanceLimit);
        }
        let existing = current.map(|index| &self.instances[index]);
        let ms = |value: u32| u64::from(value) * MICROS_PER_MS;
        // §3.1: a replacement keeps the current tick timing.
        let keep_timing = |interval_ms: u32| {
            existing
                .and_then(|existing| existing.next_tick_at)
                .map_or_else(
                    || {
                        now.checked_add(ms(interval_ms))
                            .ok_or(ConditionRefusal::TimeOverflow)
                    },
                    Ok,
                )
        };
        let next_sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or(ConditionRefusal::SequenceExhausted)?;
        let mut instance = ConditionInstance {
            definition: definition.clone(),
            provenance: ConditionProvenance {
                historical_source: None,
                source,
                source_kind,
                definition_key: definition.key.clone(),
                definition_revision: definition.revision,
                lineage: None,
            },
            sequence: self.next_sequence,
            ends_at: None,
            next_tick_at: None,
            immediate_due: None,
            started_at: now,
            regeneration_phase: None,
            elapsed_before_start: 0,
            tick_debt_us: 0,
            immediate_debt_us: 0,
            remaining_total: 0,
            scheduled_damage: None,
            sequence_step: 0,
            sequence_repetition: 0,
            speed_delta: 0,
            speed_base: facts.base_speed,
            mana_shield_capacity: 0,
            mana_shield_remaining: 0,
            buff_delta: ConditionBuffDelta::default(),
        };
        match definition.values {
            ConditionValues::DamageSchedule { .. } => {
                let spec = definition
                    .damage_schedule
                    .as_ref()
                    .ok_or(ConditionRefusal::DrawFailed)?;
                let cursor = spec.compile(facts)?;
                if let Some(existing) = existing
                    && !force_schedule_update
                    && instance.provenance.source_kind != ConditionSourceKind::Field
                    && spec.comparison_total(&cursor) <= existing.remaining_total
                {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                let first = cursor.current().ok_or(ConditionRefusal::DrawFailed)?;
                instance.remaining_total = cursor.remaining;
                instance.next_tick_at = Some(keep_timing(first.interval_ms)?);
                instance.immediate_due = (!spec.delayed()).then_some(now);
                instance.scheduled_damage = Some(cursor);
            }

            ConditionValues::TimedStatus {
                kind: _,
                duration_ms,
            } => {
                if existing.is_some_and(|old| ms(duration_ms) < old.remaining_at(now)) {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::DrawFailed)?,
                );
            }
            ConditionValues::SourceAttributes { duration_ms, .. } => {
                let end = now
                    .checked_add(ms(duration_ms))
                    .ok_or(ConditionRefusal::DrawFailed)?;
                if existing
                    .and_then(|i| i.ends_at)
                    .is_some_and(|old| old > end)
                {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                instance.ends_at = Some(end);
            }
            ConditionValues::RationalSpeed {
                paralysis,
                range,
                duration_ms,
            } => {
                instance.speed_delta =
                    if paralysis && i64::from(facts.base_speed) < PARALYSIS_SPEED_FLOOR {
                        0
                    } else {
                        let (low, high) = range.endpoints(facts.base_speed)?;
                        draw_speed_endpoints(paralysis, low, high, facts)?
                    };
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::DrawFailed)?,
                );
            }

            ConditionValues::Speed {
                paralysis,
                range,
                duration_ms,
            } => {
                instance.speed_delta = draw_speed_delta(paralysis, range, facts)?;
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::TimeOverflow)?,
                );
            }
            ConditionValues::DamageOverTime {
                total_min,
                total_max,
                interval_ms,
                delayed,
                ..
            } => {
                if let Some(existing) = existing {
                    let midpoint = (u64::from(total_min) + u64::from(total_max)) / 2;
                    let is_field = instance.provenance.source_kind == ConditionSourceKind::Field;
                    if !is_field && midpoint <= u64::from(existing.remaining_total) {
                        return Err(ConditionRefusal::KeptCurrent);
                    }
                }
                instance.remaining_total =
                    draw_in_range(total_min, total_max, facts, COND_DOT_TOTAL_DRAW)?;
                instance.next_tick_at = Some(keep_timing(interval_ms)?);
                instance.immediate_due = (!delayed).then_some(now);
            }
            ConditionValues::DamageSequence {
                steps,
                len,
                delayed,
                ..
            } => {
                let total = sequence_total(&steps[..usize::from(len)])
                    .ok_or(ConditionRefusal::ArithmeticBounds)?;
                if existing.is_some_and(|old| {
                    source_kind != ConditionSourceKind::Field && total <= old.remaining_total
                }) {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                instance.remaining_total = total;
                instance.next_tick_at = Some(keep_timing(steps[0].interval_ms)?);
                instance.immediate_due = (!delayed).then_some(now);
            }
            ConditionValues::AgonyRamp {
                start,
                repetitions,
                interval_ms,
                delayed,
            } => {
                let ramp = u64::from(start.min(repetitions));
                let plateau = u64::from(repetitions) - ramp;
                instance.remaining_total =
                    u32::try_from(ramp * (ramp + 1) / 2 + plateau * u64::from(start))
                        .map_err(|_| ConditionRefusal::ArithmeticBounds)?;
                instance.sequence_repetition = repetitions;
                instance.next_tick_at = Some(keep_timing(interval_ms)?);
                instance.immediate_due = (!delayed).then_some(now);
            }
            ConditionValues::Agony {
                total_min,
                total_max,
                interval_ms,
                delayed,
                ..
            } => {
                // §3.5: replace when the new total is at least the remaining one; an undrawn
                // total counts as the midpoint (§3.1). The replacement follows §3.1.
                if let Some(existing) = existing {
                    let midpoint = (u64::from(total_min) + u64::from(total_max)) / 2;
                    if midpoint < u64::from(existing.remaining_total) {
                        return Err(ConditionRefusal::KeptCurrent);
                    }
                }
                instance.remaining_total =
                    draw_in_range(total_min, total_max, facts, COND_DOT_TOTAL_DRAW)?;
                instance.next_tick_at = Some(keep_timing(interval_ms)?);
                instance.immediate_due = (!delayed).then_some(now);
            }
            ConditionValues::Gate { duration_ms, .. } => {
                // §3.5: refresh the duration, also when the new one is shorter.
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::TimeOverflow)?,
                );
            }
            ConditionValues::FoodRegeneration {
                added_ms,
                interval_ms,
            } => {
                let remaining = existing.map_or(0, |existing| existing.remaining_at(now));
                if let Some(existing) = existing.filter(|_| remaining > 0) {
                    instance.started_at = existing.started_at;
                }
                let total = remaining
                    .checked_add(ms(added_ms))
                    .ok_or(ConditionRefusal::TimeOverflow)?;
                if remaining > 0 && total >= ms(FOOD_REGENERATION_CAP_MS) {
                    return Err(ConditionRefusal::Full);
                }
                instance.ends_at = Some(
                    now.checked_add(total)
                        .ok_or(ConditionRefusal::TimeOverflow)?,
                );
                if let Some(existing) = existing.filter(|_| remaining > 0) {
                    instance.started_at = existing.started_at;
                }
                instance.next_tick_at = Some(if remaining > 0 {
                    keep_timing(interval_ms)?
                } else {
                    now.checked_add(ms(interval_ms))
                        .ok_or(ConditionRefusal::TimeOverflow)?
                });
            }
            ConditionValues::Recovery {
                duration_ms,
                interval_ms,
            } => {
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::TimeOverflow)?,
                );
                instance.next_tick_at = Some(keep_timing(interval_ms)?);
            }
            ConditionValues::ManaShield { duration_ms } => {
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::TimeOverflow)?,
                );
                instance.mana_shield_capacity = facts.mana_shield_capacity;
                instance.mana_shield_remaining = facts.mana_shield_capacity;
            }
            ConditionValues::SpellRegeneration {
                duration_ms,
                health_interval_ms,
                mana_interval_ms,
                health_gain,
                mana_gain,
                ..
            } => {
                // Crystal condition.cpp:436-447,1287-1298: same COMBAT/subid
                // refuses a shorter duration and preserves both elapsed counters.
                if existing.is_some_and(|old| {
                    old.ends_at.is_none() || ms(duration_ms) < old.remaining_at(now)
                }) {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                let phase = existing
                    .and_then(ConditionInstance::regeneration_phase_at_next_tick)
                    .unwrap_or_default();
                if let Some(old) = existing {
                    instance.started_at = old.started_at;
                    instance.elapsed_before_start = old.elapsed_before_start;
                }
                let age = instance.age_at(now);
                let h = ms(health_interval_ms)
                    .saturating_sub(age.saturating_sub(phase.health_last_age_us));
                let m =
                    ms(mana_interval_ms).saturating_sub(age.saturating_sub(phase.mana_last_age_us));
                instance.regeneration_phase = Some(phase);
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::TimeOverflow)?,
                );
                // Zero-gain source markers retain lifetime/conflict state but no tick debt.
                instance.next_tick_at = if health_gain != 0 || mana_gain != 0 {
                    Some(
                        now.checked_add(h.min(m))
                            .ok_or(ConditionRefusal::TimeOverflow)?,
                    )
                } else {
                    None
                };
            }
            ConditionValues::Attributes {
                duration_ms,
                damage_dealt_percent,
                ..
            } => {
                if existing
                    .is_some_and(|v| v.ends_at.is_none() || ms(duration_ms) < v.remaining_at(now))
                {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                let base = 100_i32
                    .checked_add(self.intense_hex_delta_at(now).damage_dealt)
                    .and_then(|base| base.checked_add(external_damage_delta))
                    .ok_or(ConditionRefusal::ArithmeticBounds)?;
                instance.buff_delta.damage_dealt = source_buff_delta(base, damage_dealt_percent)?;
                instance.ends_at = Some(now + ms(duration_ms));
            }
            ConditionValues::IntenseHex {
                duration_ms,
                damage_dealt_percent,
                healing_received_percent,
            } => {
                if existing
                    .is_some_and(|v| v.ends_at.is_none() || ms(duration_ms) < v.remaining_at(now))
                {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                let base = 100_i32
                    .checked_add(self.attribute_damage_delta_at(now))
                    .and_then(|base| base.checked_add(external_damage_delta))
                    .ok_or(ConditionRefusal::ArithmeticBounds)?;
                instance.buff_delta.damage_dealt =
                    source_buff_delta(base, u32::from(damage_dealt_percent))?;
                instance.buff_delta.healing_received =
                    source_buff_delta(100, u32::from(healing_received_percent))?;
                instance.ends_at = Some(now + ms(duration_ms));
            }
            ConditionValues::SpellSkills { duration_ms, .. }
            | ConditionValues::Invisible { duration_ms } => {
                if existing
                    .is_some_and(|v| v.ends_at.is_none() || ms(duration_ms) < v.remaining_at(now))
                {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                instance.ends_at = Some(now + ms(duration_ms));
            }
            ConditionValues::ItemOutfit { duration_ms }
            | ConditionValues::Outfit { duration_ms, .. } => {
                // Crystal Condition::updateCondition: incoming ticks=-1 always
                // refreshes Outfit; only finite applications compare remaining time.
                if !definition.permanent_outfit
                    && existing.is_some_and(|v| {
                        v.ends_at.is_none() || ms(duration_ms) < v.remaining_at(now)
                    })
                {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                instance.ends_at = if definition.permanent_outfit {
                    None
                } else {
                    Some(now + ms(duration_ms))
                };
            }
            ConditionValues::Light { duration_ms, .. }
            | ConditionValues::SpellLight { duration_ms, .. } => {
                if existing.is_some_and(|existing| ms(duration_ms) < existing.remaining_at(now)) {
                    return Err(ConditionRefusal::KeptCurrent);
                }
                instance.ends_at = Some(
                    now.checked_add(ms(duration_ms))
                        .ok_or(ConditionRefusal::TimeOverflow)?,
                );
            }
        }
        let sequence = instance.sequence;
        self.next_sequence = next_sequence;
        let replaced = current.is_some();
        if let Some(index) = current {
            self.instances.remove(index);
        }
        self.instances.push(instance);
        if matches!(
            definition.values,
            ConditionValues::Gate {
                gate: ConditionGate::Pacified,
                ..
            }
        ) {
            self.pacified_applied_at = Some(now);
        }
        Ok(Applied { sequence, replaced })
    }

    /// Remaining immunity on the removed conflict key. CONDITIONS-0 §5 deliberately binds
    /// the key; haste and paralysis therefore share this temporary immunity.
    pub fn cleanse_immunity_remaining(&self, key: ConflictKey, now: u64) -> u64 {
        let key = shared_mutation_slot(key);
        self.cleanse_immunities
            .iter()
            .find(|immunity| shared_mutation_slot(immunity.key) == key)
            .map_or(0, |immunity| immunity.until.saturating_sub(now))
    }

    fn cleanse_candidate(instance: &ConditionInstance<S>, now: u64) -> bool {
        let kind = instance.definition.condition_type();
        // Tibia news #8935/#8960 (2026): Cleanse removes Hex and grants immunity.
        // Keep this exception local to Cleanse; other negative dispels do not gain Hex.
        (instance.definition.is_negative() || kind == ConditionType::IntenseHex)
            && kind != ConditionType::DamageOverTime(DotElement::Drown)
            && instance.ends_at.is_none_or(|end| end > now)
            && (!matches!(kind, ConditionType::DamageOverTime(_)) || instance.remaining_total > 0)
    }

    /// Eligible live instances for an owner's single draw across its condition stores.
    pub fn cleanse_candidate_count(&self, now: u64) -> usize {
        self.instances
            .iter()
            .filter(|instance| Self::cleanse_candidate(instance, now))
            .count()
    }

    /// Prepares a selection already drawn by the composed owner, without another draw.
    /// The index follows live instance sequence order. The owner must retain its preimage
    /// fence when publishing this plan, just as for `prepare_cleanse`.
    pub fn prepare_cleanse_at_index(
        &self,
        facts: &ApplicationFacts<'_>,
        index: usize,
    ) -> Result<Option<CleansePlan>, ConditionRefusal> {
        let mut candidates: Vec<_> = self
            .instances
            .iter()
            .filter(|instance| Self::cleanse_candidate(instance, facts.now))
            .collect();
        candidates.sort_by_key(|instance| instance.sequence);
        let Some(instance) = candidates.get(index) else {
            return Ok(None);
        };
        let immune_until = facts
            .now
            .checked_add(u64::from(CLEANSE_IMMUNITY_MS) * MICROS_PER_MS)
            .ok_or(ConditionRefusal::TimeOverflow)?;
        Ok(Some(CleansePlan {
            sequence: instance.sequence,
            key: shared_mutation_slot(instance.definition.condition_type().conflict_key()),
            immune_until,
        }))
    }

    /// Chooses one eligible negative or Hex instance without changing the store. Drowning and
    /// already expired conditions are excluded; selection is stable in instance sequence order.
    pub fn prepare_cleanse(
        &self,
        facts: &ApplicationFacts<'_>,
    ) -> Result<Option<CleansePlan>, ConditionRefusal> {
        let index = match self.cleanse_candidate_count(facts.now) {
            0 => return Ok(None),
            1 => 0,
            count => {
                let draw = deterministic_decision_u64(
                    facts.decision_root,
                    facts.occurrence,
                    COND_CLEANSE_PICK,
                    0,
                )
                .map_err(|_| ConditionRefusal::DrawFailed)?;
                let count = u64::try_from(count).map_err(|_| ConditionRefusal::DrawFailed)?;
                usize::try_from(draw % count).map_err(|_| ConditionRefusal::DrawFailed)?
            }
        };
        self.prepare_cleanse_at_index(facts, index)
    }

    /// Applies the retained plan once. A removed or replaced instance is never substituted
    /// with another candidate; replay neither removes another condition nor extends immunity.
    pub fn commit_cleanse(&mut self, plan: CleansePlan) -> bool {
        let key = shared_mutation_slot(plan.key);
        let Some(index) = self.instances.iter().position(|instance| {
            instance.sequence == plan.sequence
                && shared_mutation_slot(instance.definition.condition_type().conflict_key()) == key
        }) else {
            return false;
        };
        self.instances.remove(index);
        self.cleanse_immunities
            .retain(|immunity| shared_mutation_slot(immunity.key) != key);
        self.cleanse_immunities.push(CleanseImmunity {
            key,
            until: plan.immune_until,
        });
        true
    }

    /// §3.4: the ticks due at `now`, in `(due, sequence)` order. One simulation tick (`now`)
    /// deals at most `COND0-RL-03` ticks per actor, across every pass at that `now`; the rest stay
    /// due, in order, for the next simulation tick (`RUN_EACH_BOUNDED`), and none is dropped.
    /// Instances whose time is over and whose ticks are all dealt end here.
    pub fn take_due(&mut self, now: u64, facts: TickFacts) -> Vec<ConditionTick<S>> {
        self.take_due_matching(
            now.into(),
            facts,
            true,
            TickSelection::All,
            RegenerationPzRewards::default(),
            usize::MAX,
        )
    }
    /// Consume one due tick under the same ordering and per-time budget as `take_due`.
    /// The caller can settle its effects before selecting the next occurrence.
    pub fn take_next_due(&mut self, now: u64, facts: TickFacts) -> Option<ConditionTick<S>> {
        self.take_due_matching(
            now.into(),
            facts,
            true,
            TickSelection::All,
            RegenerationPzRewards::default(),
            1,
        )
        .pop()
    }
    /// Only a just-applied field's immediate tick; retained overdue conditions are untouched.
    pub fn take_due_source_application(
        &mut self,
        now: u64,
        facts: TickFacts,
        source: &S,
    ) -> Vec<ConditionTick<S>>
    where
        S: PartialEq,
    {
        let matches =
            |provenance: &ConditionProvenance<S>| provenance.source.as_ref() == Some(source);
        self.take_due_matching(
            now.into(),
            facts,
            true,
            TickSelection::SourceApplication(&matches),
            RegenerationPzRewards::default(),
            usize::MAX,
        )
    }
    /// Independent qualified regeneration must not drain unknown combat ticks.
    pub fn take_due_non_damage(&mut self, now: u64, facts: TickFacts) -> Vec<ConditionTick<S>> {
        self.take_due_matching(
            now.into(),
            facts,
            false,
            TickSelection::All,
            RegenerationPzRewards::default(),
            usize::MAX,
        )
    }
    pub fn take_due_with_regeneration(
        &mut self,
        now: u64,
        facts: TickFacts,
        rewards: RegenerationPzRewards,
    ) -> Vec<ConditionTick<S>> {
        self.take_due_matching(
            now.into(),
            facts,
            true,
            TickSelection::All,
            rewards,
            usize::MAX,
        )
    }
    pub fn take_due_non_damage_with_regeneration(
        &mut self,
        now: u64,
        facts: TickFacts,
        rewards: RegenerationPzRewards,
    ) -> Vec<ConditionTick<S>> {
        self.take_due_matching(
            now.into(),
            facts,
            false,
            TickSelection::All,
            rewards,
            usize::MAX,
        )
    }
    /// Tick just the named regeneration condition for an owner without combat cadence.
    pub fn take_due_spell_regeneration(&mut self, now: u64, key: &str) -> Vec<ConditionTick<S>> {
        self.take_due_matching(
            now.into(),
            TickFacts::default(),
            false,
            TickSelection::SpellRegeneration(key),
            RegenerationPzRewards::default(),
            usize::MAX,
        )
    }

    /// Player periodic turns compare actual deadlines while sharing the existing
    /// millisecond pass with legacy player condition writes.
    pub fn take_due_in_player_pass(
        &mut self,
        now: u64,
        facts: TickFacts,
        damage: bool,
    ) -> Vec<ConditionTick<S>> {
        let pass_at = self.pass_at.max(now - now % MICROS_PER_MS);
        self.take_due_matching(
            TickClock { now, pass_at },
            facts,
            damage,
            TickSelection::All,
            RegenerationPzRewards::default(),
            usize::MAX,
        )
    }

    fn take_due_matching(
        &mut self,
        clock: TickClock,
        facts: TickFacts,
        damage: bool,
        selection: TickSelection<'_, S>,
        regeneration_rewards: RegenerationPzRewards,
        limit: usize,
    ) -> Vec<ConditionTick<S>> {
        let TickClock { now, pass_at } = clock;
        if !matches!(selection, TickSelection::SpellRegeneration(_)) {
            self.cleanse_immunities
                .retain(|immunity| immunity.until > now);
        }
        if self.pass_at != pass_at {
            self.pass_at = pass_at;
            self.pass_ticks = 0;
        }
        let mut ticks = Vec::new();
        while self.pass_ticks < COND0_RL_03_DAMAGE_TICKS_PER_SIM_TICK && ticks.len() < limit {
            let next = self
                .instances
                .iter()
                .enumerate()
                .filter_map(|(index, instance)| {
                    let selected = match selection {
                        TickSelection::All => true,
                        TickSelection::SourceApplication(matches) => {
                            matches(&instance.provenance) && instance.immediate_due == Some(now)
                        }
                        TickSelection::SpellRegeneration(key) => {
                            instance.definition.key() == key
                                && matches!(
                                    instance.definition.values,
                                    ConditionValues::SpellRegeneration { .. }
                                )
                        }
                    };
                    if !selected {
                        return None;
                    }
                    if !damage
                        && matches!(
                            instance.definition.condition_type(),
                            ConditionType::DamageOverTime(_) | ConditionType::Agony
                        )
                    {
                        return None;
                    }
                    let scheduled = instance
                        .next_tick_at
                        .filter(|&due| instance.ends_at.is_none_or(|end| due <= end));
                    let immediate = instance
                        .immediate_due
                        .map(|due| (due, instance.immediate_debt_us, true));
                    let scheduled = scheduled.map(|due| (due, instance.tick_debt_us, false));
                    let (due, debt, immediate) = [immediate, scheduled]
                        .into_iter()
                        .flatten()
                        .min_by_key(|(due, debt, immediate)| {
                            (i128::from(*due) - i128::from(*debt), !immediate)
                        })?;
                    (due <= now).then_some((
                        i128::from(due) - i128::from(debt),
                        instance.sequence,
                        index,
                        due,
                        debt,
                        immediate,
                    ))
                })
                .min();
            let Some((_, _, index, due, debt, immediate)) = next else {
                break;
            };
            let instance = &mut self.instances[index];
            let previous_next = instance.next_tick_at;
            let mut respect_tick_debt = true;
            let kind = match instance.definition.values {
                ConditionValues::DamageSchedule { element } => {
                    // A malformed internal cursor must not emit a fabricated tick or remove
                    // a condition. Preserve earlier valid ticks and this pass's consumed budget.
                    let Some(cursor) = instance.scheduled_damage.as_mut() else {
                        return ticks;
                    };
                    let Some(segment) = cursor.current() else {
                        return ticks;
                    };
                    if immediate {
                        instance.immediate_due = None;
                    }
                    // As in the sequence path, the application tick is consumed even on the
                    // condition's own field; only later field-standing ticks retain a segment.
                    if immediate
                        || facts.standing_on_field != Some(element)
                        || facts.in_protection_zone
                    {
                        cursor.consume();
                    }
                    instance.remaining_total = cursor.remaining;
                    // The next source segment's interval begins after the current tick. A
                    // standing field reuses this same segment rather than consuming it.
                    instance.next_tick_at = cursor.current().and_then(|next| {
                        due.checked_add(u64::from(next.interval_ms) * MICROS_PER_MS)
                    });
                    TickKind::Damage {
                        element,
                        amount: segment.amount,
                        refused: facts.in_protection_zone && !element.ticks_in_protection_zone(),
                    }
                }

                ConditionValues::DamageSequence {
                    element,
                    steps,
                    len,
                    ..
                } => {
                    let step = steps[usize::from(instance.sequence_step)];
                    let amount = step.amount.min(instance.remaining_total);
                    if immediate {
                        instance.immediate_due = None;
                    }
                    // Source getNextDamage pops the application tick even on
                    // its own field; only later field-standing ticks retain it.
                    if immediate
                        || facts.standing_on_field != Some(element)
                        || facts.in_protection_zone
                    {
                        instance.remaining_total -= amount;
                        instance.sequence_repetition += 1;
                        if instance.sequence_repetition >= step.repetitions {
                            instance.sequence_repetition = 0;
                            instance.sequence_step += 1;
                        }
                    }
                    instance.next_tick_at = if instance.sequence_step < len {
                        Some(
                            due + u64::from(steps[usize::from(instance.sequence_step)].interval_ms)
                                * MICROS_PER_MS,
                        )
                    } else {
                        None
                    };
                    TickKind::Damage {
                        element,
                        amount,
                        refused: facts.in_protection_zone && !element.ticks_in_protection_zone(),
                    }
                }
                ConditionValues::DamageOverTime {
                    element,
                    per_tick,
                    interval_ms,
                    ..
                } => {
                    if immediate {
                        instance.immediate_due = None;
                    } else {
                        instance.next_tick_at =
                            due.checked_add(u64::from(interval_ms) * MICROS_PER_MS);
                    }
                    let amount = per_tick.min(instance.remaining_total);
                    if facts.standing_on_field != Some(element) || facts.in_protection_zone {
                        instance.remaining_total -= amount;
                    }
                    TickKind::Damage {
                        element,
                        amount,
                        refused: facts.in_protection_zone && !element.ticks_in_protection_zone(),
                    }
                }
                ConditionValues::AgonyRamp {
                    start, interval_ms, ..
                } => {
                    let amount = start.min(instance.sequence_repetition);
                    instance.remaining_total -= amount;
                    if immediate {
                        instance.immediate_due = None;
                    }
                    instance.sequence_repetition = instance.sequence_repetition.saturating_sub(1);
                    instance.next_tick_at = (instance.sequence_repetition > 0)
                        .then(|| due + u64::from(interval_ms) * MICROS_PER_MS);
                    TickKind::Agony {
                        amount,
                        refused: false,
                    }
                }
                ConditionValues::Agony {
                    per_tick,
                    interval_ms,
                    ..
                } => {
                    if immediate {
                        instance.immediate_due = None;
                    } else {
                        instance.next_tick_at =
                            due.checked_add(u64::from(interval_ms) * MICROS_PER_MS);
                    }
                    // No element, so no field keeps it: every occurrence is used up.
                    let amount = per_tick.min(instance.remaining_total);
                    instance.remaining_total -= amount;
                    TickKind::Agony {
                        amount,
                        refused: false,
                    }
                }
                ConditionValues::FoodRegeneration { interval_ms, .. }
                | ConditionValues::Recovery { interval_ms, .. } => {
                    let key = instance.definition.condition_type().conflict_key();
                    instance.next_tick_at = due.checked_add(u64::from(interval_ms) * MICROS_PER_MS);
                    TickKind::Regeneration {
                        key,
                        suppressed: facts.in_protection_zone
                            && key == ConflictKey::FoodRegeneration,
                    }
                }
                ConditionValues::SpellRegeneration {
                    health_gain,
                    health_interval_ms,
                    mana_gain,
                    mana_interval_ms,
                    ..
                } => {
                    let elapsed = instance.age_at(due).saturating_sub(debt);
                    let current_age = instance.age_at(now);
                    let h = u64::from(health_interval_ms) * MICROS_PER_MS;
                    let m = u64::from(mana_interval_ms) * MICROS_PER_MS;
                    let mut phase = instance
                        .regeneration_phase_at_next_tick()
                        .unwrap_or_default();
                    let hp = if facts.in_protection_zone {
                        regeneration_rewards.health
                    } else {
                        1
                    };
                    let mp = if facts.in_protection_zone {
                        regeneration_rewards.mana
                    } else {
                        1
                    };
                    // PZ accumulators keep growing and reset only when that
                    // resource may pulse. An unblocked pool pulses once at
                    // current online age, never retroactively for its PZ time.
                    let h_age = if phase.health_blocked && hp > 0 {
                        current_age
                    } else {
                        elapsed
                    };
                    let m_age = if phase.mana_blocked && mp > 0 {
                        current_age
                    } else {
                        elapsed
                    };
                    let health_due = hp > 0 && h_age.saturating_sub(phase.health_last_age_us) >= h;
                    let mana_due = mp > 0 && m_age.saturating_sub(phase.mana_last_age_us) >= m;
                    if health_due {
                        phase.health_last_age_us = h_age;
                    }
                    if mana_due {
                        phase.mana_last_age_us = m_age;
                    }
                    phase.health_blocked = hp == 0;
                    phase.mana_blocked = mp == 0;
                    let poll = current_age
                        .checked_add(u64::from(COND0_RL_02_MIN_TICK_INTERVAL_MS) * MICROS_PER_MS);
                    let next_age = |last: u64, interval: u64, blocked: bool| {
                        let due = last.checked_add(interval);
                        if blocked {
                            match (due, poll) {
                                (Some(a), Some(b)) => Some(a.max(b)),
                                _ => None,
                            }
                        } else {
                            due
                        }
                    };
                    let next_age = [
                        next_age(phase.health_last_age_us, h, phase.health_blocked),
                        next_age(phase.mana_last_age_us, m, phase.mana_blocked),
                    ]
                    .into_iter()
                    .flatten()
                    .min();
                    // Compute from online age rather than a potentially clamped
                    // process timestamp, preserving both pools across rebase.
                    instance.tick_debt_us = 0;
                    instance.next_tick_at = next_age.and_then(|age| {
                        if age < instance.elapsed_before_start {
                            instance.tick_debt_us = instance.elapsed_before_start - age;
                            Some(instance.started_at)
                        } else {
                            instance
                                .started_at
                                .checked_add(age - instance.elapsed_before_start)
                        }
                    });
                    respect_tick_debt = false;
                    instance.regeneration_phase = Some(phase);
                    TickKind::SpellRegeneration {
                        health_gain: if health_due {
                            health_gain.saturating_mul(u32::from(hp))
                        } else {
                            0
                        },
                        mana_gain: if mana_due {
                            mana_gain.saturating_mul(u32::from(mp))
                        } else {
                            0
                        },
                        suppressed: facts.in_protection_zone && hp == 0 && mp == 0,
                    }
                }
                // Speed, mana shield and light never schedule a tick.
                _ => {
                    instance.next_tick_at = None;
                    continue;
                }
            };
            if respect_tick_debt
                && debt > 0
                && (!immediate || instance.next_tick_at != previous_next)
                && let Some(next) = instance.next_tick_at
            {
                let interval = next.saturating_sub(due);
                instance.next_tick_at = Some(due.saturating_add(interval.saturating_sub(debt)));
                instance.tick_debt_us = debt.saturating_sub(interval);
            }
            if immediate {
                instance.immediate_debt_us = 0;
            }
            self.pass_ticks += 1;
            ticks.push(ConditionTick {
                due,
                sequence: instance.sequence,
                kind,
                provenance: instance.provenance.clone(),
            });
        }
        self.instances.retain(|instance| {
            if let TickSelection::SpellRegeneration(key) = selection
                && (instance.definition.key() != key
                    || !matches!(
                        instance.definition.values,
                        ConditionValues::SpellRegeneration { .. }
                    ))
            {
                return true;
            }
            match instance.ends_at {
                None => instance.definition.permanent_outfit || instance.remaining_total > 0,
                Some(end) => end > now || instance.next_tick_at.is_some_and(|due| due <= end),
            }
        });
        self.expire_outfit_overlay(now);
        ticks
    }

    /// §3.5: the gate families and `agony` end only by their duration, death or the §6.3
    /// lifecycle; no dispel names them.
    pub fn dispel_key(&mut self, key: ConflictKey) -> usize {
        let key = shared_mutation_slot(key);
        if matches!(key, ConflictKey::Gate(_) | ConflictKey::Agony) {
            return 0;
        }
        let before = self.instances.len();
        self.instances.retain(|instance| {
            shared_mutation_slot(instance.definition.condition_type().conflict_key()) != key
        });
        before - self.instances.len()
    }
    pub fn cleanse_negative(&mut self) -> usize {
        let before = self.instances.len();
        self.instances
            .retain(|instance| !instance.definition.is_negative());
        before - self.instances.len()
    }

    /// §6.1 death: every instance ends, and so does the pacified application a later target
    /// would otherwise be measured against.
    pub fn clear_on_death(&mut self) {
        self.instances.clear();
        self.outfit_overlay = None;
        self.cleanse_immunities.clear();
        self.pacified_applied_at = None;
    }
}

/// §3.5 gates. Once the action is identified they run before every other cast and attack
/// admission check (protection zone included), before cost and cooldown; a refusal spends nothing.
impl<S: Clone> ConditionStore<S> {
    /// §3.5: the same current-time view for a gate family.
    pub fn has_gate(&self, gate: ConditionGate, now: u64) -> bool {
        self.get(ConflictKey::Gate(gate))
            .is_some_and(|instance| instance.ends_at.is_some_and(|end| now < end))
    }

    /// §3.5 spell cast admission: `muted` refuses any spell cast; `pacified` and `powerless`
    /// refuse one whose authored profile is `targeting.aggressive`. The first refusal in the
    /// order `muted`, `pacified`, `powerless` answers alone.
    pub fn spell_cast_gate(&self, aggressive: bool, now: u64) -> Result<(), ConditionGate> {
        if self.has_gate(ConditionGate::Muted, now) {
            return Err(ConditionGate::Muted);
        }
        self.rune_gate(aggressive, now)
    }

    /// §3.5 rune admission: `pacified` and `powerless` refuse an aggressive rune, in that
    /// order; `muted` never gates a rune.
    pub fn rune_gate(&self, aggressive: bool, now: u64) -> Result<(), ConditionGate> {
        if !aggressive {
            return Ok(());
        }
        [ConditionGate::Pacified, ConditionGate::Powerless]
            .into_iter()
            .find(|&gate| self.has_gate(gate, now))
            .map_or(Ok(()), Err)
    }

    /// §3.5 attack target admission: `pacified` refuses setting an attack target.
    pub fn attack_target_gate(&self, now: u64) -> Result<(), ConditionGate> {
        if self.has_gate(ConditionGate::Pacified, now) {
            return Err(ConditionGate::Pacified);
        }
        Ok(())
    }

    /// ATTACK-0 §4 (as amended by #2106): a `pacified` was applied at or after `since`, current
    /// or since expired. A target held from `since` is cleared by that application.
    pub fn pacified_applied_since(&self, since: u64) -> bool {
        self.pacified_applied_at.is_some_and(|at| at >= since)
    }
}

fn sequence_total(steps: &[DotSequenceStep]) -> Option<u32> {
    steps.iter().try_fold(0u32, |sum, s| {
        sum.checked_add(s.amount.checked_mul(s.repetitions)?)
    })
}
fn sequence_duration(steps: &[DotSequenceStep]) -> Option<u32> {
    steps.iter().try_fold(0u32, |sum, s| {
        sum.checked_add(s.interval_ms.checked_mul(s.repetitions)?)
    })
}

/// §3.4: merges each actor's due ticks into the channel order `(due, actor, sequence)`.
///
/// `COND0-RL-03` bounds each actor on its own: the order covers the ticks that run in this
/// simulation tick. An actor's capped ticks do not hold back other actors' keys; they run in the
/// actor's next simulation ticks, keeping their original `due`, so they sort ahead of anything
/// newly due there.
pub fn channel_tick_order<A: Ord + Copy, S>(
    per_actor: impl IntoIterator<Item = (A, Vec<ConditionTick<S>>)>,
) -> Vec<(A, ConditionTick<S>)> {
    let mut all: Vec<(A, ConditionTick<S>)> = per_actor
        .into_iter()
        .flat_map(|(actor, ticks)| ticks.into_iter().map(move |tick| (actor, tick)))
        .collect();
    all.sort_by_key(|(actor, tick)| (tick.due, *actor, tick.sequence));
    all
}

fn draw_in_range(
    min: u32,
    max: u32,
    facts: &ApplicationFacts<'_>,
    purpose: &str,
) -> Result<u32, ConditionRefusal> {
    if min == max {
        return Ok(min);
    }
    let value = deterministic_decision_u64(facts.decision_root, facts.occurrence, purpose, 0)
        .map_err(|_| ConditionRefusal::DrawFailed)?;
    let span = u64::from(max - min) + 1;
    Ok(min + u32::try_from(value % span).map_err(|_| ConditionRefusal::DrawFailed)?)
}

/// §3 speed: the target is drawn uniformly in the range; the delta is target − base, fixed now.
/// Paralysis keeps the target at least 40 and leaves a base under 40 unchanged.
fn draw_speed_delta(
    paralysis: bool,
    range: SpeedRange,
    facts: &ApplicationFacts<'_>,
) -> Result<i64, ConditionRefusal> {
    let base = i64::from(facts.base_speed);
    if paralysis && base < PARALYSIS_SPEED_FLOOR {
        return Ok(0);
    }
    let end = |a: i32, b: i32| (i64::from(a) * (base - 40) + i64::from(b) * 1_000) / 1_000;
    let (low, high) = {
        let (x, y) = (end(range.a_min, range.b_min), end(range.a_max, range.b_max));
        (x.min(y), x.max(y))
    };
    draw_speed_endpoints(paralysis, low, high, facts)
}

fn draw_speed_endpoints(
    paralysis: bool,
    low: i64,
    high: i64,
    facts: &ApplicationFacts<'_>,
) -> Result<i64, ConditionRefusal> {
    let target = if low == high {
        low
    } else {
        let value =
            deterministic_decision_u64(facts.decision_root, facts.occurrence, COND_SPEED_DRAW, 0)
                .map_err(|_| ConditionRefusal::DrawFailed)?;
        let span = u64::try_from(i128::from(high) - i128::from(low) + 1)
            .map_err(|_| ConditionRefusal::DrawFailed)?;
        i64::try_from(i128::from(low) + i128::from(value % span))
            .map_err(|_| ConditionRefusal::DrawFailed)?
    };
    let target = if paralysis {
        target.max(PARALYSIS_SPEED_FLOOR)
    } else {
        target
    };
    target
        .checked_sub(i64::from(facts.base_speed))
        .ok_or(ConditionRefusal::DrawFailed)
}

#[cfg(test)]
#[path = "condition_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "reconciled_condition_tests.rs"]
mod reconciled_condition_tests;

#[cfg(test)]
#[path = "reconciled_schedule_tests.rs"]
mod reconciled_schedule_tests;

#[cfg(test)]
#[path = "condition_gate_tests.rs"]
mod condition_gate_tests;

#[cfg(test)]
#[path = "condition_soulpit_hex_tests.rs"]
mod condition_soulpit_hex_tests;

#[path = "condition_suppression.rs"]
mod condition_suppression;

#[path = "condition_bed_regen.rs"]
mod bed_regen;
