//! ITEM-USE-1c (ITEM-USE-0 §5, §6): the Channel owner's use of food and potions from the main
//! backpack tree or from equipment through a definition hotkey. PREPARE checks the requirements,
//! the gate (one use in flight, `ITEMUSE0-RL-01`, the cooldowns) and `FULL` in the owner lane
//! and starts the cooldown. Only a known commit of the one-item DUR-03 transaction applies the effect.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PromotionScrollText {
    used: String,
    success: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static PROMOTION_SCROLL: std::sync::LazyLock<PromotionScrollText> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/items/promotion-scroll.json"
        ))
        .expect("invalid embedded items/promotion-scroll.json")
    });

#[cfg(test)]
#[test]
fn loads_promotion_scroll() {
    assert!(!PROMOTION_SCROLL.used.is_empty() && !PROMOTION_SCROLL.success.is_empty());
}

mod arbaziloth_rod;
#[path = "drome_cube_use.rs"]
pub(super) mod drome_cube;
pub(super) mod from_memory;
#[path = "item_use_gourmet.rs"]
pub(super) mod gourmet;
pub(super) mod premium_scroll;
mod rotten_essence;
mod soul_war_source;
#[path = "item_use_temple_scroll.rs"]
pub(super) mod temple_scroll;

use std::future::Future;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::time::Duration;

use oteryn_gameplay_items::concoctions::Concoction;
use oteryn_gameplay_items::hotkey_search::HotkeyRefusal;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::connection::{EarnedNotice, UseCommand, UseOutcome};
use super::item_view::ItemKey;
use super::session_ingress::UseReceipt;
use crate::content::native_gameplay::{ItemProfileRecord, NativeGameplayState};
use crate::content::{
    ActiveGeneration, ReferenceBaseVocation, ReferenceItemConsumption, ReferenceItemField,
    ReferenceItemTarget, ReferenceItemUseRequirements, ReferencePotionRestore,
    ReferenceRestoreResource,
};
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::consume_transform::ConsumeTransformFences;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{BackpackEntry, CurrentCharacterItemFence, InventoryItem};
use crate::durability::item_use::concoction::stamina_extension_after;
use crate::durability::item_use::fluid::{
    ItemFluidChange, ItemFluidOutcome, ItemFluidRequest, ItemFluidSplash,
};
use crate::durability::item_use::premium_scroll::is_premium_scroll;
use crate::durability::item_use::promotion_scroll::{
    self, PromotionScrollOutcome, PromotionScrollReceiptKey,
};
use crate::durability::item_use::{
    ItemUseError, ItemUseFlaskPlan, ItemUseInventory, ItemUseKind, ItemUseOutcome, ItemUseRequest,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ApplicationFacts, CommandId, CommandRef, ConditionDefinition, ConditionSourceKind,
    DamageSchedule,
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeScopeRefV1};
use crate::interaction_chest_use::entry_chest;
use crate::spell::Vocation;
use crate::spell::actor_conditions::eat_food;
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[path = "condition_potions.rs"]
pub(super) mod condition_potions;
pub(super) use condition_potions::utterance as condition_potion_utterance;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/use-cooldowns.json"),
    potion_cooldown_ms: u64,
    food_cooldown_ms: u64,
    world_action_ms: u64,
    world_use_with_seconds: u64,
    wheel_action_ms: u64,
);
pub(super) const WORLD_ACTION_MS: u64 = PROFILE.world_action_ms;
pub(super) const WORLD_USE_WITH_SECONDS: u64 = PROFILE.world_use_with_seconds;
pub(super) const WHEEL_ACTION_MS: u64 = PROFILE.wheel_action_ms;

/// `ITEMUSE0-RL-01`: item uses per actor per second.
pub(super) const ITEMUSE0_RL_01_USES_PER_SECOND: usize = 5;
/// `ITEMUSE0-RL-04`: the ambiguous-commit bound before the in-flight slot is freed.
pub(super) const ITEMUSE0_RL_04_AMBIGUOUS_MS: u64 = 2_000;
/// Crystal 201189f config.lua.dist:455 / src/lua/creature/actions.cpp:624-627: shared potion delay.
const POTION_COOLDOWN_MS: u64 = PROFILE.potion_cooldown_ms;
/// The `food` cooldown. `PARITY_PENDING`: no official value.
const FOOD_COOLDOWN_MS: u64 = PROFILE.food_cooldown_ms;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GroundFields {
    #[serde(rename = "bare")]
    _bare: serde::de::IgnoredAny,
    #[serde(rename = "tool")]
    _tool: serde::de::IgnoredAny,
    splash_id: u32,
    splash_ms: u64,
    #[serde(rename = "transform")]
    _transform: serde::de::IgnoredAny,
    #[serde(rename = "transform_ms")]
    _transform_ms: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static GROUND_FIELDS: std::sync::LazyLock<GroundFields> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/ground-fields.json"
    ))
    .expect("invalid embedded items/ground-fields.json")
});

#[cfg(test)]
#[test]
fn loads_ground_fields() {
    assert!(GROUND_FIELDS.splash_id > 0 && GROUND_FIELDS.splash_ms > 0);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FoodActions {
    units: std::collections::HashMap<String, u16>,
    empty_speech: String,
    speech: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static FOODS: std::sync::LazyLock<FoodActions> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/food-actions.json"
    ))
    .expect("invalid embedded items/food-actions.json")
});

#[cfg(test)]
#[test]
fn loads_foods() {
    assert!(
        !FOODS.units.is_empty()
            && FOODS
                .units
                .values()
                .all(|units| units.checked_mul(12).is_some())
    );
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FluidActions {
    sources: Vec<(u32, u32, u8)>,
    dawnport_town: u32,
    drunk: Vec<u8>,
    drunk_ms: u32,
    poison: u8,
    poison_interval_ms: u32,
    poison_max: u32,
    poison_min: u32,
    poison_initial: u32,
    poison_threshold: u32,
    dawnport_reserve: u32,
    restores: Vec<(u8, ReferencePotionRestore)>,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static FLUIDS: std::sync::LazyLock<FluidActions> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/fluid-actions.json"
    ))
    .expect("invalid embedded items/fluid-actions.json")
});

#[cfg(test)]
#[test]
fn loads_fluids() {
    assert!(
        !FLUIDS.sources.is_empty()
            && FLUIDS.sources.iter().all(|(lo, hi, _)| lo <= hi)
            && FLUIDS
                .restores
                .iter()
                .all(|(_, r)| r.min > 0 && r.min <= r.max)
    );
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_CONSUMABLE_LOOKUP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STALL_NEXT_CONSUMABLE_ACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    static LOSE_PROMOTION_SCROLL_ACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static INTERRUPT_PROMOTION_SCROLL_COMMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn lose_next_promotion_scroll_ack() {
    LOSE_PROMOTION_SCROLL_ACK.set(true);
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn interrupt_next_promotion_scroll_commit() {
    INTERRUPT_PROMOTION_SCROLL_COMMIT.set(true);
}

/// The item-use state of one present actor; runtime state only (ITEM-USE-0 §9 item 3).
#[derive(Debug, Default)]
struct ItemUseGate {
    /// Owner-clock milliseconds at which each cooldown ends. Both start at PREPARE and stay after
    /// a failed commit (§5), a deliberate deviation from Canary. `PARITY_PENDING`.
    food_ready_ms: u64,
    potion_ready_ms: u64,
    /// The PREPARE time of the one use in flight.
    in_flight_since_ms: Option<u64>,
    /// The owner-clock times of the attempts admitted in the last second (`ITEMUSE0-RL-01`).
    recent_ms: Vec<u64>,
    /// The items reserved by a use whose commit is ambiguous: unspendable until reconciliation,
    /// the next admission of the Character, which rereads the durable state (the gate is keyed by
    /// the GameSession and goes with it).
    unspendable: Vec<[u8; 16]>,
    /// The last decided CommandId and its result: a replay of it returns that result.
    last: Option<(u64, UseDisposition)>,
    last_utterance: Option<oteryn_protocol_oteryn::world_object::PotionUtterance>,
    /// The CommandId of the last item move that memory answered.
    last_move: Option<u64>,
    /// The CommandId of the last Quick Loot, and its result when memory answered it.
    last_quick_loot: Option<(u64, Option<Vec<u8>>)>,
    /// The owner-clock times of the moves that memory answered in the last second.
    moves_ms: Vec<u64>,
    /// W09: retain a Cube PREPARE across cancellation/unknown COMMIT, never re-plan it.
    cube_pending: Option<Box<drome_cube::PendingCubeUse>>,
    /// Keep the exact stamina and custody plan until the transaction has a known outcome.
    stamina_pending: Option<Box<RetainedStaminaExtension>>,
    recovered_drink: Option<(u64, TypedDefinitionRef, DrinkEffect)>,
    source_pending: Option<Box<soul_war_source::PendingSourceUse>>,
    source_last: Option<(u64, [u8; 32], UseDisposition)>,
    arbaziloth_rod_last: Option<(u64, [u8; 32], UseDisposition)>,
    essence_pending: Option<Box<rotten_essence::PendingEssenceUse>>,
    essence_last: Option<(u64, [u8; 32], [u8; 32], UseDisposition)>,
}

impl ItemUseGate {
    /// Admits one attempt before any read: a replay, the one use in flight and `ITEMUSE0-RL-01`.
    fn admit(&mut self, command_id: u64, now_ms: u64) -> Result<(), UseDisposition> {
        if let Some((last, disposition)) = self.last
            && last == command_id
        {
            return Err(disposition);
        }
        if self
            .in_flight_since_ms
            .is_some_and(|since| now_ms.saturating_sub(since) < ITEMUSE0_RL_04_AMBIGUOUS_MS)
        {
            return Err(UseDisposition::Exhausted);
        }
        self.in_flight_since_ms = None;
        self.recent_ms
            .retain(|admitted| now_ms.saturating_sub(*admitted) < 1_000);
        if self.recent_ms.len() >= ITEMUSE0_RL_01_USES_PER_SECOND {
            return Err(UseDisposition::Exhausted);
        }
        self.recent_ms.push(now_ms);
        Ok(())
    }

    /// PREPARE: the cooldown of `kind` is checked and started and the use is put in flight.
    fn start(&mut self, kind: ItemUseKind, now_ms: u64) -> Result<(), UseDisposition> {
        if self.in_flight_since_ms.is_some() {
            return Err(UseDisposition::Exhausted);
        }
        let (ready, cooldown) = match kind {
            ItemUseKind::Food => (&mut self.food_ready_ms, FOOD_COOLDOWN_MS),
            ItemUseKind::Potion => (&mut self.potion_ready_ms, POTION_COOLDOWN_MS),
            ItemUseKind::HirelingLamp { .. } | ItemUseKind::HirelingFood { .. } => {
                return Err(UseDisposition::Rejected);
            }
            // The concoction cooldown is durable. Scrolls have no cooldown of their own.
            ItemUseKind::Concoction
            | ItemUseKind::StaminaExtension { .. }
            | ItemUseKind::PromotionScroll
            | ItemUseKind::PremiumScroll
            | ItemUseKind::TempleScroll => {
                self.in_flight_since_ms = Some(now_ms);
                return Ok(());
            }
            ItemUseKind::PickRefine { .. }
            | ItemUseKind::DromeCube { .. }
            | ItemUseKind::MountTaming
            | ItemUseKind::ProficiencyCatalyst
            | ItemUseKind::ProficiencyOrb
            | ItemUseKind::RottenEssence
            | ItemUseKind::SoulWarSourceUse { .. }
            // The cooldowns of a rune are the ones of its spell.
            | ItemUseKind::RuneCharge => {
                return Err(UseDisposition::Rejected);
            }
        };
        if now_ms < *ready {
            return Err(UseDisposition::Exhausted);
        }
        *ready = now_ms.saturating_add(cooldown);
        self.in_flight_since_ms = Some(now_ms);
        Ok(())
    }

    /// PREPARE of a drink: Crystal's fluid action has no cooldown of its own, so only the one
    /// use in flight and `ITEMUSE0-RL-01` (at admission) bound it.
    fn start_drink(&mut self, now_ms: u64) -> Result<(), UseDisposition> {
        if self.in_flight_since_ms.is_some() {
            return Err(UseDisposition::Exhausted);
        }
        self.in_flight_since_ms = Some(now_ms);
        Ok(())
    }

    fn settle_consumable(
        &mut self,
        command: u64,
        disposition: UseDisposition,
        reserved: &[[u8; 16]],
    ) {
        self.unspendable.retain(|item| !reserved.contains(item));
        self.settle(command, disposition, &[]);
    }

    /// A known outcome frees the slot. An ambiguous one keeps it until `ITEMUSE0-RL-04` from
    /// PREPARE and leaves the reserved items unspendable.
    fn settle(&mut self, command_id: u64, disposition: UseDisposition, ambiguous: &[[u8; 16]]) {
        if ambiguous.is_empty() {
            self.in_flight_since_ms = None;
        }
        self.unspendable.extend_from_slice(ambiguous);
        self.last = Some((command_id, disposition));
        self.last_utterance = None;
    }
}

/// The item-use gates of the Channel's present actors, kept beside their vitals (and so locked
/// after `runtime`).
#[derive(Debug, Default)]
pub struct ItemUseGates(Vec<(ExactActorRef, GameSessionId, ItemUseGate)>);

#[derive(Clone, Copy)]
pub(super) enum CooldownClass {
    Food,
    Potion,
    Other,
}
impl ItemUseGates {
    pub(super) fn essence_pending(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0
            .iter()
            .any(|(a, s, gate)| *a == actor && *s == session && gate.essence_pending.is_some())
    }

    pub(super) fn reserved_sources(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &[[u8; 16]] {
        self.0
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
            .map_or(&[], |(_, _, gate)| gate.unspendable.as_slice())
    }

    pub(super) fn cooldown_remaining(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        class: CooldownClass,
        now_ms: u64,
    ) -> Option<u64> {
        runtime.player_control_facts(actor, session).ok()?;
        let Some((_, _, gate)) = self
            .0
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
        else {
            return Some(0);
        };
        let own = match class {
            CooldownClass::Food => gate.food_ready_ms,
            CooldownClass::Potion => gate.potion_ready_ms,
            CooldownClass::Other => 0,
        }
        .saturating_sub(now_ms);
        let in_flight = gate.in_flight_since_ms.map_or(0, |since| {
            since
                .saturating_add(ITEMUSE0_RL_04_AMBIGUOUS_MS)
                .saturating_sub(now_ms)
        });
        let recent = gate
            .recent_ms
            .iter()
            .filter(|time| now_ms.saturating_sub(**time) < 1000);
        let rate = if recent.clone().count() >= ITEMUSE0_RL_01_USES_PER_SECOND {
            recent
                .map(|time| time.saturating_add(1000).saturating_sub(now_ms))
                .min()
                .unwrap_or(0)
        } else {
            0
        };
        Some(own.max(in_flight).max(rate))
    }
    #[cfg(test)]
    pub(super) fn start_test_potion(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_ms: u64,
    ) -> Option<()> {
        let gate = self.gate(runtime, actor, session)?;
        gate.start(ItemUseKind::Potion, now_ms).ok()?;
        gate.settle(1, UseDisposition::Committed, &[]);
        Some(())
    }
    pub(super) fn stamina_extension_pending(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.0
            .iter()
            .any(|(a, s, gate)| *a == actor && *s == session && gate.stamina_pending.is_some())
    }

    /// A use that memory answered and that spends nothing: a repeat of it is answered the same.
    pub(super) fn used(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        command: u64,
    ) {
        if let Some(gate) = self.gate(runtime, actor, session) {
            gate.last = Some((command, UseDisposition::Committed));
            gate.last_utterance = None;
        }
    }

    pub(super) fn settle_recovered_promotion_scroll(
        &mut self,
        actor: ExactActorRef,
        command: crate::foundation::CommandRef,
        disposition: UseDisposition,
    ) {
        if let Some((_, _, gate)) = self.0.iter_mut().find(|(present, session, _)| {
            *present == actor && *session == command.game_session_id()
        }) {
            gate.settle(command.command_id().get(), disposition, &[]);
        }
    }

    pub(in crate::gameplay_transport) fn house_transfer_ready(
        &self,
        actor: ExactActorRef,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> bool {
        !self.0.iter().any(|(_, session, _)| *session == destination)
            && self
                .0
                .iter()
                .filter(|(present, session, _)| *present == actor && *session == source)
                .all(|(_, _, gate)| {
                    gate.in_flight_since_ms.is_none() && gate.unspendable.is_empty()
                })
    }

    /// Genuine scope handoff retains rate/cooldown clocks. The old CommandId
    /// memo belongs to the retired source namespace and cannot answer a new
    /// destination command with the same number. Native receipts remain there.
    pub(in crate::gameplay_transport) fn move_house(
        &mut self,
        actor: ExactActorRef,
        source: GameSessionId,
        destination: GameSessionId,
    ) {
        for (present, session, gate) in &mut self.0 {
            if *present == actor && *session == source {
                *session = destination;
                gate.last = None;
                gate.last_utterance = None;
                gate.last_move = None;
                gate.last_quick_loot = None;
                gate.essence_last = None;
                gate.source_last = None;
                gate.arbaziloth_rod_last = None;
            }
        }
    }

    /// The gate of the committed player of `session`. Gates of actors no longer present go.
    fn gate(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&mut ItemUseGate> {
        runtime.player_control_facts(actor, session).ok()?;
        self.0.retain(|(present, held, _)| {
            runtime.player_control_facts(*present, *held).is_ok()
                || runtime.house_player_control_facts(*present, *held).is_ok()
        });
        let index = match self
            .0
            .iter()
            .position(|(a, s, _)| *a == actor && *s == session)
        {
            Some(index) => index,
            None => {
                self.0.push((actor, session, ItemUseGate::default()));
                self.0.len() - 1
            }
        };
        self.0.get_mut(index).map(|(_, _, gate)| gate)
    }
}

/// A parked lamp can finish during a checkpoint, before its original USE is retried.
/// Keep that terminal refusal in the existing use memo; current authority must not turn
/// the same previously refused command into a newly prepared lamp placement.
pub(super) fn remember_hireling_result(
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
    disposition: UseDisposition,
) {
    let gates = &mut states.item_uses.0;
    let index = if let Some(index) = gates
        .iter()
        .position(|(a, s, _)| *a == actor && *s == session)
    {
        index
    } else {
        gates.push((actor, session, ItemUseGate::default()));
        gates.len() - 1
    };
    gates[index].2.last = Some((command, disposition));
    gates[index].2.last_utterance = None;
}

pub(super) fn hireling_refusal(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
) -> Option<UseDisposition> {
    states
        .item_uses
        .0
        .iter()
        .find(|(a, s, _)| *a == actor && *s == session)?
        .2
        .last
        .filter(|(id, result)| *id == command && *result != UseDisposition::Committed)
        .map(|(_, result)| result)
}

/// What a known commit applies.
#[derive(Clone)]
pub(super) enum Effect {
    Food {
        seconds: u16,
        speech: Option<&'static str>,
    },
    Potion {
        restores: Vec<ReferencePotionRestore>,
        percent: u64,
    },
}

/// Crystal 201189f8, data/scripts/actions/items/foods.lua:101,127-133,144-154.
/// These actions use the donor's food units (12 seconds each) and eat speech.
fn crystal_food(definition: &TypedDefinitionRef) -> Option<Effect> {
    if definition.family != "Item" || definition.revision_ref != "definition-r1" {
        return None;
    }
    let units = *FOODS.units.get(&definition.production_key)?;
    Some(Effect::Food {
        seconds: units * 12,
        speech: Some(if units == 0 {
            &FOODS.empty_speech
        } else {
            &FOODS.speech
        }),
    })
}

#[derive(Debug, Clone)]
pub(super) struct DrinkEffect {
    restore: Option<ReferencePotionRestore>,
    condition: Option<DrinkCondition>,
}

#[derive(Debug, Clone)]
enum DrinkCondition {
    Drunk,
    Poison { dawnport: bool },
}

#[derive(Debug, Clone)]
struct RetainedStaminaExtension {
    request: ItemUseRequest,
    wire: Vec<u8>,
}

pub(super) struct RetainedConsumable {
    pub(super) fence: CurrentCharacterItemFence,
    pub(super) receipt: ConsumableReceipt,
}

pub(super) enum ConsumableReceipt {
    Fluid(ItemFluidRequest, Option<DrinkEffect>),
    WealthDuplex(ItemUseRequest),
    KooldownAid,
    ItemUse(ItemUseRequest, Option<Effect>, bool),
    ConditionPotion,
    RottenEssence(
        crate::durability::character_progression::CurrentCharacterGameplayFence,
        crate::durability::quest_state::rotten_essence::RottenEssenceUse,
    ),
}

#[derive(Debug, PartialEq, Eq)]
enum ConsumableSettlement {
    NotCommitted,
    Committed,
    IssuedUnknown,
}

impl From<Result<bool, ItemUseError>> for ConsumableSettlement {
    fn from(receipt: Result<bool, ItemUseError>) -> Self {
        match receipt {
            Ok(true) => Self::Committed,
            Ok(false) => Self::NotCommitted,
            Err(_) => Self::IssuedUnknown,
        }
    }
}

enum UseSource {
    Handle(ItemKey),
    Definition(NonZeroU32),
}

fn stamina_handle_binding(handle: NonZeroU64) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"oteryn:stamina-extension-use:v1")
        .chain_update([2])
        .chain_update(handle.get().to_be_bytes())
        .finalize()
        .into()
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static LOSE_STAMINA_ACK: std::cell::Cell<bool>;
}

impl UseSource {
    fn stamina_wire_binding(&self) -> Option<[u8; 32]> {
        let hash = Sha256::new().chain_update(b"oteryn:stamina-extension-use:v1");
        Some(
            match self {
                Self::Handle(ItemKey::Instance(id)) => hash.chain_update([0]).chain_update(id),
                Self::Definition(id) => hash.chain_update([1]).chain_update(id.get().to_be_bytes()),
                Self::Handle(_) => return None,
            }
            .finalize()
            .into(),
        )
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn retain_consumable(
        &self,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        receipt: ConsumableReceipt,
    ) {
        self.mark_use_receipt(
            command,
            Some(UseReceipt::Consumable(Arc::new(RetainedConsumable {
                fence,
                receipt,
            }))),
        );
    }

    pub(super) fn reward_use_unresolved(
        &self,
        error: &crate::durability::reward_claim_mint::RewardClaimMintError,
    ) -> bool {
        matches!(error,
            crate::durability::reward_claim_mint::RewardClaimMintError::Unavailable(error)
            if super::command_write::record_use_error(error))
    }

    pub(super) async fn crystal_write_result(
        &self,
        command: UseCommand,
        write: impl Future<
            Output = Result<
                Option<crate::durability::consume_transform::ConsumeTransformResult>,
                crate::durability::DurabilityError,
            >,
        >,
    ) -> Result<Option<crate::durability::consume_transform::ConsumeTransformResult>, ()> {
        #[cfg(test)]
        let write = super::command_write::test_use_writer(write);
        self.transform_use_result(command, write.await)
    }

    pub(super) fn transform_use_result(
        &self,
        command: UseCommand,
        result: Result<
            Option<crate::durability::consume_transform::ConsumeTransformResult>,
            crate::durability::DurabilityError,
        >,
    ) -> Result<Option<crate::durability::consume_transform::ConsumeTransformResult>, ()> {
        use crate::durability::DurabilityError;
        match result {
            Ok(result) => Ok(result),
            Err(
                error @ (DurabilityError::CommitTransactionTimeout
                | DurabilityError::CommitRejected),
            ) => {
                super::command_write::record_use_error(&error);
                self.complete_consumable(command, UseDisposition::Rejected);
                Ok(Some(
                    crate::durability::consume_transform::ConsumeTransformResult {
                        disposition: UseDisposition::Rejected,
                        fresh: false,
                        effects: serde_json::Value::Null,
                        recipe: None,
                    },
                ))
            }
            Err(error) => {
                super::command_write::record_use_error(&error);
                Err(())
            }
        }
    }

    pub(super) fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        if let Ok(id) = CommandId::new(command.command_id) {
            self.states
                .command_ingress
                .complete_item_use(CommandRef::new(command.game_session_id, id), disposition);
        }
    }

    pub(super) async fn recover_consumable(
        &self,
        actor: Option<ExactActorRef>,
        command: UseCommand,
        wire: &[u8],
        receipt: &ConsumableReceipt,
    ) -> Option<()> {
        let fence = command.item_fence?;
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let _condition_permit = if matches!(
            receipt,
            ConsumableReceipt::ConditionPotion | ConsumableReceipt::ItemUse(_, Some(_), _)
        ) {
            Some(self.optional_spell_lane_permit().await?)
        } else {
            None
        };
        let committed = match receipt {
            ConsumableReceipt::RottenEssence(original, input) => {
                self.root
                    .reconcile_rotten_essence_use(self.character, *original, input)
                    .await
                    .ok()?
                    .is_some()
                    || input.already_held()
            }
            ConsumableReceipt::ItemUse(request, _, equipped) => self
                .root
                .read_item_use_receipt_from(self.character, fence, request.clone(), *equipped)
                .await
                .ok()?,
            ConsumableReceipt::ConditionPotion => self
                .root
                .replay_settled_use(
                    crate::durability::command_replay::ReceiptKey {
                        command: reference,
                        command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                        payload: wire,
                    },
                    fence,
                )
                .await
                .ok()?
                .is_some_and(|receipt| {
                    !matches!(
                        receipt,
                        crate::durability::command_replay::CommandReceipt::Stale
                    )
                }),
            ConsumableReceipt::WealthDuplex(request) => self
                .root
                .read_wealth_duplex_receipt(self.character, fence, request.clone(), wire.to_vec())
                .await
                .ok()?,
            ConsumableReceipt::Fluid(request, _) => self
                .root
                .read_item_fluid_receipt(self.character, fence, request.clone(), wire.to_vec())
                .await
                .ok()?,
            ConsumableReceipt::KooldownAid => self
                .root
                .read_retained_kooldown_aid_receipt(self.character, fence, reference, wire.to_vec())
                .await
                .ok()?,
        };
        let disposition = if committed {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let ingress = &self.states.command_ingress;
        if !ingress.pending_reconciliation(reference) {
            return Some(());
        }
        // ITEM-USE-0: reconciliation proves the spend, but never grants a late
        // food regeneration or restore-potion effect.
        if let (Some(actor), ConsumableReceipt::RottenEssence(_, input)) = (actor, receipt) {
            let gate = rotten_essence::gate(&mut states, &runtime, actor, command.game_session_id);
            gate.essence_pending = None;
            gate.settle_consumable(
                command.command_id,
                disposition,
                &[input.item.source_item_instance_id],
            );
        }
        if let Some(actor) = actor
            && let Some(gate) = states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
        {
            match receipt {
                ConsumableReceipt::ItemUse(request, _, _) => {
                    gate.settle_consumable(
                        command.command_id,
                        disposition,
                        &[request.source_item_instance_id],
                    );
                }
                ConsumableReceipt::RottenEssence(..) => {}
                ConsumableReceipt::ConditionPotion => {}
                ConsumableReceipt::KooldownAid if committed => {
                    gate.recover_kooldown_aid(command.command_id, wire);
                }
                ConsumableReceipt::KooldownAid => {
                    gate.finish_cube(command.command_id, disposition);
                }
                ConsumableReceipt::WealthDuplex(request) => {
                    gate.settle_consumable(
                        command.command_id,
                        disposition,
                        &[request.source_item_instance_id],
                    );
                }
                ConsumableReceipt::Fluid(request, effect) => {
                    if let Some(effect) = effect
                        && committed
                    {
                        gate.recovered_drink = Some((
                            command.command_id,
                            request.change.definition.clone(),
                            effect.clone(),
                        ));
                    }
                    let reserved: Vec<_> = fluid_sources(request).collect();
                    gate.settle_consumable(command.command_id, disposition, &reserved);
                }
            }
        }
        ingress.complete_item_use(reference, disposition)
    }

    pub(super) fn finish_resumed_drink(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        if !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
            || runtime.spell_batch_pending(actor)
        {
            return;
        }
        if let Some((command_id, definition, effect)) = states
            .item_uses
            .gate(runtime, actor, session)
            .and_then(|gate| gate.recovered_drink.take())
        {
            self.apply_drink_effect(
                runtime,
                states,
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: None,
                },
                &definition,
                effect,
            );
        }
    }

    fn apply_drink_effect(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        command: UseCommand,
        definition: &TypedDefinitionRef,
        effect: DrinkEffect,
    ) {
        let session = command.game_session_id;
        if let Some(restore) = effect.restore {
            states.analyser.supply(actor, session, definition, 1);
            apply_effect(
                runtime,
                states,
                actor,
                session,
                command.command_id,
                (
                    &Effect::Potion {
                        restores: vec![restore],
                        percent: 100,
                    },
                    false,
                ),
                self.owner_ms(),
            );
        }
        if let Some(condition) = effect.condition {
            apply_drink_condition(
                runtime,
                states,
                actor,
                session,
                command.command_id,
                &condition,
                self.owner_now().get(),
            );
        }
    }

    pub(super) fn owner_ms(&self) -> u64 {
        #[cfg(test)]
        {
            let fixed = self
                .states
                .test_owner_time
                .load(std::sync::atomic::Ordering::Relaxed);
            // The injected clock stores semantic microseconds plus one.
            if let Some(micros) = fixed.checked_sub(1) {
                return micros / 1_000;
            }
        }
        u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// One `USE` of the carried-tree entry `item` under capability 15.
    pub(super) async fn use_backpack_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> UseOutcome {
        self.use_carried_item(actor, command, UseSource::Handle(item), None)
            .await
    }

    /// BAGS-0 §8: field 5 searches closed bags as well as equipment and open containers.
    pub(super) async fn use_item_definition(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        definition: NonZeroU32,
    ) -> UseOutcome {
        self.use_carried_item(actor, command, UseSource::Definition(definition), None)
            .await
    }

    /// Let the carried essence owner select its recipe before a House decoration
    /// handler applies its single-instance source requirements.
    pub(super) async fn use_rotten_essence_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        let result = Box::pin(rotten_essence::use_essence(
            self,
            actor,
            command,
            &UseSource::Handle(item),
        ))
        .await?;
        let disposition = match result {
            Ok(disposition) | Err(disposition) => disposition,
        };
        Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        })
    }

    pub(super) async fn complete_carried_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        handle: Option<NonZeroU64>,
    ) -> Option<UseOutcome> {
        if let Some(outcome) = self.use_coin(actor, command, item, false).await {
            return outcome;
        }
        if let Some(outcome) = self.use_reward_bag(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.use_lottery_ticket(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.try_moonsnow_fiddle(actor, command, item).await {
            return Some(outcome);
        }
        if let Some(outcome) = self.use_converter_item(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.use_timed_item(actor, command, item).await {
            return outcome;
        }
        Some(
            self.use_carried_item(actor, command, UseSource::Handle(item), handle)
                .await,
        )
    }

    pub(super) async fn replay_stamina_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        handle: NonZeroU64,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        if fence.game_session_id != command.game_session_id {
            return Ok(None);
        }
        let binding = stamina_handle_binding(handle);
        let _permit = self.spell_lane_permit().await.map_err(|_| ())?;
        let pending = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
                .and_then(|gate| gate.stamina_pending.as_deref())
                .filter(|pending| pending.request.command_id == command.command_id)
                .cloned()
        };
        let disposition = if let Some(pending) = pending {
            if matches!(pending.request.kind, ItemUseKind::StaminaExtension { wire_binding, .. } if wire_binding == binding)
            {
                self.finish_stamina_extension(actor, fence, pending)
                    .await
                    .map_err(|_| ())?
            } else {
                UseDisposition::Rejected
            }
        } else {
            match self
                .root
                .replay_stamina_extension(
                    self.character,
                    self.holder,
                    fence,
                    command.command_id,
                    binding,
                )
                .await
            {
                Ok(true) => UseDisposition::Committed,
                Ok(false) => return Ok(None),
                Err(ItemUseError::Unavailable(_)) => return Err(()),
                Err(_) => UseDisposition::Rejected,
            }
        };
        Ok(Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        }))
    }

    // The Channel item-use gate is deliberately closed under named House custody.
    // Use the House inventory proof solely to recognize the Stone's refusal.
    async fn is_house_stone(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        source: &UseSource,
    ) -> bool {
        use crate::durability::quest_state::adventurers_stone::STONE_KEY;
        let (item, definition) = {
            let runtime = self.runtime.lock().await;
            if runtime.house_player_control_facts(actor, session).is_err() {
                return false;
            }
            match source {
                UseSource::Handle(ItemKey::Instance(item)) => (Some(*item), None),
                UseSource::Definition(reference) => {
                    let Some((STONE_KEY, revision)) =
                        super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                            .and_then(|index| index.definition_at(*reference))
                    else {
                        return false;
                    };
                    (None, Some(revision))
                }
                UseSource::Handle(_) => return false,
            }
        };
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let Ok(inventory) = budget
            .retry_command_guard(async || {
                self.root
                    .read_house_carried_inventory(
                        self.character,
                        self.holder,
                        fence,
                        *self.channel_id.as_bytes(),
                    )
                    .await
            })
            .await
        else {
            return false;
        };
        inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .any(|entry| {
                let carried = &entry.item;
                carried.definition.production_key == STONE_KEY
                    && item.is_none_or(|item| item == carried.item_instance_id)
                    && definition.is_none_or(|revision| revision == carried.definition.revision_ref)
            })
    }

    async fn use_carried_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: UseSource,
        handle: Option<NonZeroU64>,
    ) -> UseOutcome {
        let mut potion_utterance = None;
        let disposition = match self
            .item_use(actor, command, source, handle, &mut potion_utterance)
            .await
        {
            Ok(disposition) | Err(disposition) => disposition,
        };
        UseOutcome {
            disposition,
            committed: None,
            earned: EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance,
            refusal_detail: None,
        }
    }

    async fn item_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: UseSource,
        handle: Option<NonZeroU64>,
        utterance: &mut Option<oteryn_protocol_oteryn::world_object::PotionUtterance>,
    ) -> Result<UseDisposition, UseDisposition> {
        use oteryn_protocol_oteryn::world_object::PotionUtterance;
        let fence = command.item_fence.ok_or(UseDisposition::Rejected)?;
        let session = command.game_session_id;
        if fence.game_session_id != session {
            return Err(UseDisposition::Rejected);
        }
        if !super::hireling::resolve_pending_lamp(self, actor, session).await {
            return Err(UseDisposition::Rejected);
        }
        if let Some(result) =
            Box::pin(rotten_essence::use_essence(self, actor, command, &source)).await
        {
            return result;
        }
        // Bind the exact ingress before resolving live inventory. A replay after return/relog
        // answers from its record without selecting a different lamp or using a new tile.
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            use crate::durability::house_hireling::HirelingLampInput;
            let input = match &source {
                UseSource::Handle(ItemKey::Instance(id)) => {
                    Some(HirelingLampInput::ItemInstance(*id))
                }
                UseSource::Definition(wanted) => {
                    Some(HirelingLampInput::ItemDefinition(wanted.get()))
                }
                _ => None,
            };
            if let Some(input) = input {
                if let Some(disposition) = super::hireling::replay_lamp(self, actor, command, input)
                    .await
                    .map_err(|_| UseDisposition::Rejected)?
                {
                    return Ok(disposition);
                }
                if let Some(refused) = hireling_refusal(
                    &*self.states.spell_states.lock().await,
                    actor,
                    session,
                    command.command_id,
                ) {
                    return Err(refused);
                }
                let lamp = match &source {
                    UseSource::Handle(ItemKey::Instance(id)) => Some(*id),
                    UseSource::Definition(wanted) => {
                        let is_lamp = {
                            let runtime = self.runtime.lock().await;
                            super::item_ref_admission::pinned_index(
                                &runtime,
                                self.active_generation,
                            )
                            .and_then(|index| index.definition_at(*wanted))
                            .is_some_and(|(key, _)| {
                                key == crate::durability::house_hireling::HIRELING_LAMP_KEY
                            })
                        };
                        if is_lamp {
                            let mut owned = self
                                .root
                                .read_owned_hirelings(
                                    self.character,
                                    self.holder,
                                    fence,
                                    *self.channel_id.as_bytes(),
                                )
                                .await
                                .map_err(|_| UseDisposition::Rejected)?
                                .into_iter()
                                .filter(|h| h.position.is_none())
                                .filter_map(|h| h.lamp);
                            let first = owned.next();
                            if owned.next().is_some() {
                                return Err(UseDisposition::Rejected);
                            }
                            first
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(lamp) = lamp
                    && self
                        .root
                        .hireling_lamp_identity(self.character, fence, lamp)
                        .await
                        .map_err(|_| UseDisposition::Rejected)?
                        .is_some()
                {
                    return super::hireling::use_lamp(self, actor, command, lamp, input)
                        .await
                        .ok_or(UseDisposition::Rejected);
                }
            }
        }
        if let Some(result) = gourmet::use_gourmet(self, actor, command, &source).await {
            return result;
        }
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) && self.is_house_stone(actor, session, fence, &source).await
        {
            return Err(self.refuse_stone(session));
        }
        // Lock order (SPELL-LOCK-2 §1.2): the lane before any Channel guard, held through the
        // item commit and its effect, so no spell stages or commits a successor of this actor's
        // state meanwhile. `None` is retryable with no side effect while the lane is fenced.
        let permit = self
            .optional_spell_lane_permit()
            .await
            .ok_or(UseDisposition::Rejected)?;
        let wire_binding = handle
            .map(stamina_handle_binding)
            .or_else(|| source.stamina_wire_binding());
        let pending = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            // A pending spell commit or a durable spell reserving this actor's
            // state refuses the use before anything is burned.
            if states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?
                .stamina_pending
                .clone()
        };
        if let Some(pending) = pending {
            let same_command = pending.request.command_id == command.command_id;
            super::use_admission::forget_use_inventory();
            if same_command
                && !matches!(pending.request.kind,
                ItemUseKind::StaminaExtension { wire_binding: expected, .. } if wire_binding == Some(expected))
            {
                return Err(UseDisposition::Rejected);
            }
            let result = self
                .finish_stamina_extension(actor, fence, *pending)
                .await?;
            if same_command {
                return Ok(result);
            }
        }
        if let Some(binding) = wire_binding
            && !super::use_admission::is_fresh(command)
            && self
                .root
                .replay_stamina_extension(
                    self.character,
                    self.holder,
                    fence,
                    command.command_id,
                    binding,
                )
                .await
                .map_err(|_| UseDisposition::Rejected)?
        {
            return Ok(UseDisposition::Committed);
        }
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let gate = states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            if gate.last.is_some_and(|(id, _)| id == command.command_id) {
                *utterance = gate.last_utterance;
            }
            gate.admit(command.command_id, self.owner_ms())?;
        }
        let native = self
            .active_generation
            .and_then(ActiveGeneration::native_gameplay)
            .ok_or(UseDisposition::Rejected)?;
        let crystal_request = if let UseSource::Definition(wanted) = &source
            && native
                .item_index()
                .and_then(|index| index.definition_at(*wanted))
                .is_some_and(|(key, _)| {
                    key == crate::durability::consume_transform::CRYSTAL_PACKAGE
                }) {
            use oteryn_protocol_oteryn::world_object::{
                UseIntent, UseTarget, encode_item_use_intent,
            };
            let intent = UseIntent {
                target: UseTarget::ItemByDefinition(*wanted),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            };
            let request = crate::durability::consume_transform::ConsumeTransformRequest {
                command: crate::foundation::CommandRef::new(
                    session,
                    crate::foundation::CommandId::new(command.command_id)
                        .map_err(|_| UseDisposition::Rejected)?,
                ),
                source: [0; 16],
                target: None,
                intent: encode_item_use_intent(&intent).map_err(|_| UseDisposition::Rejected)?,
            };
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::CrystalPackage),
            );
            let receipt = self
                .root
                .unpack_crystal(
                    ConsumeTransformFences {
                        permit: &permit,
                        recovery: self.character,
                        node: self.holder,
                        item: fence,
                    },
                    request.clone(),
                    native,
                    &super::item_ref_admission::NativeItemWeights(native),
                    true,
                )
                .await
                .map_err(|_| {
                    self.mark_use_receipt(command, None);
                    super::command_write::record_read_failed();
                    UseDisposition::Rejected
                })?;
            if let Some(receipt) = receipt {
                self.record_crystal_outcome(command, receipt.disposition);
                return Ok(receipt.disposition);
            }
            self.mark_use_receipt(command, None);
            Some(request)
        } else {
            None
        };
        // A busy holder is waited out without the Channel spell lane; the lane
        // is retaken and this actor requalified before the read is retried.
        let mut lane = Some(permit);
        let inventory = self
            .read_use_inventory(fence, async |retake| {
                if !retake {
                    lane = None;
                    return true;
                }
                lane = self.optional_spell_lane_permit().await;
                if lane.is_none() {
                    return false;
                }
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                !states.is_dead(actor) && states.spell_idle(&runtime, actor, session)
            })
            .await
            .map_err(|_| {
                super::command_write::record_read_failed();
                UseDisposition::Rejected
            })?;
        let mut permit = lane.ok_or(UseDisposition::Rejected)?;
        let (source, equipped) = match source {
            UseSource::Handle(ItemKey::Instance(id)) => (id, false),
            UseSource::Handle(_) => return Err(UseDisposition::NothingToUse),
            UseSource::Definition(wanted) => {
                let runtime = self.runtime.lock().await;
                let index =
                    super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                        .ok_or(UseDisposition::Rejected)?;
                let mut states = self.states.spell_states.lock().await;
                let gate = states
                    .item_uses
                    .gate(&runtime, actor, session)
                    .ok_or(UseDisposition::Rejected)?;
                let (key, revision) = index
                    .definition_at(wanted)
                    .ok_or(UseDisposition::NothingToUse)?;
                let definition = TypedDefinitionRef {
                    family: "Item".to_owned(),
                    production_key: key.to_owned(),
                    revision_ref: revision.to_owned(),
                };
                inventory
                    .first_use_source(&definition, &gate.unspendable)
                    .map(|(item, equipped)| (item.item_instance_id, equipped))
                    .map_err(|refusal| match refusal {
                        HotkeyRefusal::NothingFound | HotkeyRefusal::EquipmentSource => {
                            UseDisposition::NothingToUse
                        }
                        HotkeyRefusal::BoundExceeded => UseDisposition::Rejected,
                    })?
            }
        };
        if !self.states.player_trades.physical(session, Some(source)) {
            return Err(UseDisposition::Rejected);
        }
        if let Some(mut request) = crystal_request {
            if equipped {
                return Err(UseDisposition::NothingToUse);
            }
            request.source = source;
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::CrystalPackage),
            );
            let content = super::item_ref_admission::NativeItemWeights(native)
                .with_suspended_imbuements(self, None);
            let write = self.root.unpack_crystal(
                ConsumeTransformFences {
                    permit: &permit,
                    recovery: self.character,
                    node: self.holder,
                    item: fence,
                },
                request,
                native,
                &content,
                false,
            );
            let result = self
                .crystal_write_result(command, write)
                .await
                .map_err(|()| UseDisposition::Rejected)?;
            let disposition =
                result.map_or(UseDisposition::Rejected, |receipt| receipt.disposition);
            self.record_crystal_outcome(command, disposition);
            return Ok(disposition);
        }
        let entry = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|entry| entry.item.item_instance_id == source);
        let item = if equipped {
            inventory
                .equipment
                .iter()
                .find(|item| item.item_instance_id == source)
        } else {
            entry.map(|entry| &entry.item)
        }
        .ok_or(UseDisposition::StaleState)?;
        if item.definition.production_key
            == crate::durability::quest_state::adventurers_stone::STONE_KEY
        {
            // Travel re-proves a carried Stone, as the Temple Scroll does.
            entry.ok_or(UseDisposition::NothingToUse)?;
            return self
                .use_adventurers_stone(actor, command, fence, source)
                .await;
        }
        if item.definition.production_key
            == crate::durability::item_use::temple_scroll::TEMPLE_SCROLL_KEY
        {
            let entry = entry.ok_or(UseDisposition::NothingToUse)?;
            return self
                .use_temple_scroll(actor, command, fence, &inventory, entry)
                .await;
        }
        if let Some(rule) = super::quest_callbacks::temporary_portal::CARRIED_PORTALS
            .iter()
            .find(|rule| rule.item == item.definition.production_key)
        {
            // A quest portal opens only from a carried item, as on the incoming port.
            entry.ok_or(UseDisposition::NothingToUse)?;
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| UseDisposition::Rejected)?;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(|_| UseDisposition::Rejected)?;
            if fence.game_session_id != session
                || fence.runtime_scope != actor.runtime_scope()
                || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                || fence.scope_ownership_generation != actor.scope_generation()
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || !lease.accepts_generation(fence.character_lease_generation)
                || !states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !self.states.player_trades.physical(session, Some(source))
            {
                return Err(UseDisposition::Rejected);
            }
            let at = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                .ok_or(UseDisposition::Rejected)?;
            let definition = &item.definition;
            if index
                .definition_ref(
                    &definition.family,
                    &definition.production_key,
                    &definition.revision_ref,
                )
                .is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            let gate = states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            if let Some((id, result)) = gate.last
                && id == command.command_id
            {
                return Ok(result);
            }
            if gate.in_flight_since_ms.is_some() || gate.unspendable.contains(&source) {
                return Err(UseDisposition::Rejected);
            }
            let disposition = rule.open(self, index, session, at.position());
            gate.settle(command.command_id, disposition, &[]);
            if disposition == UseDisposition::Committed {
                states.owner_wake.notify_one();
            }
            return Ok(disposition);
        }
        if let Some(result) = self.carried_portal(actor, command, source, item).await {
            return result;
        }
        let record = record(native, &item.definition);
        if let Some(potion) =
            oteryn_gameplay_progression::condition_potions::PotionCondition::from_key(
                &item.definition.production_key,
            )
        {
            let result = self
                .use_condition_potion(
                    &mut permit,
                    actor,
                    command,
                    fence,
                    native,
                    &inventory,
                    item,
                    equipped,
                    record.ok_or(UseDisposition::NothingToUse)?,
                    potion,
                )
                .await;
            if result == Ok(UseDisposition::Committed) {
                *utterance = Some(condition_potions::utterance(potion));
            }
            return result;
        }
        let sourced_food = crystal_food(&item.definition);
        if sourced_food.is_none()
            && let Some(record) = record
            && let ReferenceItemField::Known(_) = &record.semantics.fluid
        {
            if equipped {
                return Err(UseDisposition::NothingToUse);
            }
            let change = ItemFluidChange {
                item_instance_id: source,
                definition: item.definition.clone(),
                fluid_before: inventory.fluids.get(&source).copied().unwrap_or(0),
                fluid_after: 0,
            };
            return self.drink(permit, actor, &command, fence, change).await;
        }
        let consumption = record.map(|record| &record.semantics.consumption);
        let concoction = (item.definition.family == "Item")
            .then(|| Concoction::from_production_key(&item.definition.production_key))
            .flatten();
        let (kind, mut effect, flask) = match (sourced_food, consumption) {
            _ if concoction == Some(Concoction::StaminaExtension) => {
                let binding = wire_binding.ok_or(UseDisposition::NothingToUse)?;
                if !self
                    .flush_stamina_for_extension(actor, session, &permit)
                    .await
                {
                    return Err(UseDisposition::Rejected);
                }
                let states = self.states.spell_states.lock().await;
                let minutes_before = states
                    .stamina_extension_before(actor, session)
                    .ok_or(UseDisposition::StaleState)?;
                (
                    ItemUseKind::StaminaExtension {
                        wire_binding: binding,
                        minutes_before,
                    },
                    None,
                    ItemUseFlaskPlan::None,
                )
            }
            (Some(effect), _) => (ItemUseKind::Food, Some(effect), ItemUseFlaskPlan::None),
            _ if promotion_scroll::points(
                &item.definition.family,
                &item.definition.production_key,
            )
            .is_some() =>
            {
                (ItemUseKind::PromotionScroll, None, ItemUseFlaskPlan::None)
            }
            _ if is_premium_scroll(&item.definition.family, &item.definition.production_key) => {
                if !self.states.premium_scroll_grants_enabled {
                    return Err(UseDisposition::NotPossible);
                }
                (ItemUseKind::PremiumScroll, None, ItemUseFlaskPlan::None)
            }
            _ if item.definition.production_key
                == crate::durability::item_use::concoction::WEALTH_DUPLEX_KEY =>
            {
                (ItemUseKind::Concoction, None, ItemUseFlaskPlan::None)
            }
            (_, Some(ReferenceItemField::Known(ReferenceItemConsumption::Food(food))))
                if food.regeneration_seconds > 0 =>
            {
                let effect = Some(Effect::Food {
                    seconds: food.regeneration_seconds,
                    speech: None,
                });
                (ItemUseKind::Food, effect, ItemUseFlaskPlan::None)
            }
            (_, Some(ReferenceItemField::Known(ReferenceItemConsumption::Potion(potion)))) => {
                let flask = flask_plan(native, &inventory, item, &potion.empty_flask)?;
                let effect = Some(Effect::Potion {
                    restores: potion.restores.clone(),
                    percent: 100,
                });
                (ItemUseKind::Potion, effect, flask)
            }
            _ => return Err(UseDisposition::NothingToUse),
        };
        if equipped && !matches!(kind, ItemUseKind::Food | ItemUseKind::Potion) {
            return Err(UseDisposition::NothingToUse);
        }
        let reserved: Vec<[u8; 16]> = std::iter::once(source)
            .chain(match &flask {
                ItemUseFlaskPlan::Stack {
                    item_instance_id, ..
                }
                | ItemUseFlaskPlan::New {
                    item_instance_id, ..
                } => Some(*item_instance_id),
                ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => None,
            })
            .collect();
        let ids = crate::operator_files::uuid_v7()
            .and_then(|transaction| Ok((transaction, crate::operator_files::uuid_v7()?)));
        let (Ok((transaction_id, event_id)), Ok(occurred_at_unix_ms)) = (ids, unix_ms()) else {
            return Err(UseDisposition::Rejected);
        };
        let request = ItemUseRequest {
            kind,
            command_id: command.command_id,
            content_revision: inventory.content_revision.clone(),
            ruleset_revision: inventory.ruleset_revision.clone(),
            sim_revision: entry_chest::SIM_REVISION.to_owned(),
            transaction_id,
            event_id,
            occurred_at_unix_ms,
            server_build_id: SERVER_BUILD_ID.to_owned(),
            source_item_instance_id: source,
            source_definition: item.definition.clone(),
            source_quantity_before: item.quantity,
            flask,
        };
        // PREPARE (§5): requirements before any reservation, then FULL, then the cooldown.
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let state = (!states.is_dead(actor))
                .then(|| states.get(&runtime, actor, session))
                .flatten()
                .ok_or(UseDisposition::Rejected)?;
            if kind != ItemUseKind::PromotionScroll
                && record.is_some_and(|record| {
                    !requirements_met(&record.semantics.use_requirements, state.character_facts())
                })
            {
                return Err(UseDisposition::RequirementNotMet);
            }
            // Crystal checks fullness only when the actor already has an active food condition.
            if let Some(Effect::Food { seconds, .. }) = effect
                && eat_food(&mut state.clone(), seconds, self.owner_ms()).is_err()
            {
                return Err(UseDisposition::Full);
            }
            let gate = states.item_uses.gate(&runtime, actor, session);
            let gate = gate.ok_or(UseDisposition::Rejected)?;
            if reserved.iter().any(|id| gate.unspendable.contains(id)) {
                return Err(UseDisposition::StaleState);
            }
            gate.start(kind, self.owner_ms())?;
            if let ItemUseKind::StaminaExtension { .. } = kind {
                // The lane owner retries this exact plan if COMMIT is ambiguous or cancelled.
                gate.unspendable.push(source);
                let pending = RetainedStaminaExtension {
                    request,
                    wire: original_consumable_wire(command),
                };
                gate.stamina_pending = Some(Box::new(pending.clone()));
                drop(states);
                drop(runtime);
                return self.finish_stamina_extension(actor, fence, pending).await;
            }
            if kind == ItemUseKind::Concoction {
                gate.unspendable.extend_from_slice(&reserved);
            }
        }
        let analyser_supply =
            matches!(kind, ItemUseKind::Potion).then(|| request.source_definition.clone());
        // The two kinds that keep the receipt reservation of `UseReceipt::PromotionScroll`.
        let scroll = matches!(
            kind,
            ItemUseKind::PromotionScroll | ItemUseKind::PremiumScroll
        );
        let wealth = kind == ItemUseKind::Concoction;
        let wire = if wealth {
            self.retain_consumable(
                command,
                fence,
                ConsumableReceipt::WealthDuplex(request.clone()),
            );
            original_consumable_wire(command)
        } else {
            Vec::new()
        };
        if !wealth && !scroll {
            self.retain_consumable(
                command,
                fence,
                ConsumableReceipt::ItemUse(request.clone(), effect.clone(), equipped),
            );
        }
        let reconcile_wire = wire.clone();
        let wealth_request = wealth.then(|| request.clone());
        if scroll {
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::PromotionScroll(
                    PromotionScrollReceiptKey {
                        transaction_id: request.transaction_id,
                        source,
                    },
                )),
            );
        }
        let commit = async {
            if kind == ItemUseKind::PremiumScroll {
                let outcome = self
                    .root
                    .use_premium_scroll(self.character, self.holder, fence, request)
                    .await?;
                let (disposition, written, refusal) = premium_scroll::answer(outcome);
                if let Some(text) = refusal {
                    self.states.chat.push_quest_feedback(session, text);
                }
                return Ok((disposition, written));
            }
            if scroll {
                let redeem =
                    self.root
                        .redeem_promotion_scroll(self.character, self.holder, fence, request);
                #[cfg(test)]
                let redeem = async {
                    use std::sync::{
                        Arc,
                        atomic::{AtomicBool, Ordering},
                    };
                    if INTERRUPT_PROMOTION_SCROLL_COMMIT.replace(false) {
                        let armed = Arc::new(AtomicBool::new(true));
                        let outcome = crate::durability::with_commit_transport_loss(
                            Arc::clone(&armed),
                            redeem,
                        )
                        .await;
                        assert!(!armed.load(Ordering::Acquire), "scroll reached COMMIT");
                        return outcome;
                    }
                    redeem.await
                };
                let outcome = redeem.await?;
                #[cfg(test)]
                if outcome == PromotionScrollOutcome::Redeemed
                    && LOSE_PROMOTION_SCROLL_ACK.replace(false)
                {
                    return Err(ItemUseError::Unavailable(
                        crate::durability::DurabilityError::CommitOutcomeUnknown,
                    ));
                }
                return Ok(match outcome {
                    PromotionScrollOutcome::Redeemed => (UseDisposition::Committed, true),
                    PromotionScrollOutcome::AlreadyCommitted => (UseDisposition::Committed, false),
                    PromotionScrollOutcome::LevelRequired => {
                        (UseDisposition::RequirementNotMet, false)
                    }
                    PromotionScrollOutcome::AlreadyUsed => {
                        self.states
                            .chat
                            .push_quest_feedback(session, &PROMOTION_SCROLL.used);
                        (UseDisposition::NotPossible, false)
                    }
                });
            }
            // A refused checkout issued nothing: the same prepared plan waits for the holder.
            let retry = super::AdmissionRetryBudget::for_command(self.root);
            super::item_craft::retry_item_use_holder(&retry, async || {
                self.root
                    .commit_item_use_from(
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        wire.clone(),
                        equipped,
                    )
                    .await
            })
            .await
            .map(|outcome| {
                (
                    UseDisposition::Committed,
                    matches!(outcome, ItemUseOutcome::Written { .. }),
                )
            })
        };
        #[cfg(test)]
        let commit = async {
            if STALL_NEXT_CONSUMABLE_ACK.replace(false) {
                return crate::durability::with_stalled_commit_response(commit)
                    .await
                    .0;
            }
            commit.await
        };
        #[cfg(test)]
        let commit = super::command_write::test_use_writer(commit);
        // Let the writer classify COMMIT before consulting its receipt.
        let written = commit.await;
        let (disposition, known_commit, ambiguous) = match written {
            Ok((disposition, written)) => (disposition, written, false),
            Err(ItemUseError::StaleState) => (UseDisposition::StaleState, false, false),
            Err(ItemUseError::Cooldown) => (UseDisposition::Exhausted, false, false),
            Err(ref error) if !drome_cube::item_use_commit_unknown(error) => {
                if let ItemUseError::Unavailable(error) = error {
                    super::command_write::record_use_error(error);
                }
                (UseDisposition::Rejected, false, false)
            }
            Err(ItemUseError::Unavailable(_)) => {
                if let Some(request) = wealth_request {
                    // An uncertain COMMIT can retire the holder. Its replacement
                    // must be awaited outside the spell lane.
                    drop(permit);
                    let retry = super::AdmissionRetryBudget::for_command(self.root);
                    let receipt = super::item_craft::retry_item_use_holder(&retry, async || {
                        self.root
                            .read_wealth_duplex_receipt(
                                self.character,
                                fence,
                                request.clone(),
                                reconcile_wire.clone(),
                            )
                            .await
                    })
                    .await;
                    #[cfg(test)]
                    let receipt = fail_consumable_lookup(receipt);
                    match ConsumableSettlement::from(receipt) {
                        ConsumableSettlement::Committed => (UseDisposition::Committed, true, false),
                        ConsumableSettlement::NotCommitted => {
                            (UseDisposition::Rejected, false, false)
                        }
                        ConsumableSettlement::IssuedUnknown => {
                            // The serve loop closes with the retained USE still pending.
                            super::command_write::record_unresolved();
                            return Err(UseDisposition::Rejected);
                        }
                    }
                } else {
                    (UseDisposition::Rejected, false, true)
                }
            }
            Err(_) => (UseDisposition::Rejected, false, false),
        };
        if ambiguous {
            super::command_write::record_unresolved();
        }
        if ambiguous {
            // The live routes leave this command outstanding. Resume probes the
            // original transaction, even after the source handle has retired.
            return Err(UseDisposition::Rejected);
        }
        let vintage_bonus = known_commit
            && kind == ItemUseKind::Potion
            && self
                .root
                .vintage_potion_bonus(self.world_id)
                .await
                .unwrap_or(false);
        if known_commit
            && let Some(Effect::Potion { percent, .. }) = &mut effect
            && self
                .root
                .colours_potion_bonus(fence.runtime_scope.world_id(), occurred_at_unix_ms)
                .await
                .unwrap_or(false)
        {
            *percent = 110;
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if known_commit {
            if let Some(definition) = &analyser_supply {
                states.analyser.supply(actor, session, definition, 1);
            }
            if let Some(effect) = &effect {
                apply_effect(
                    &runtime,
                    &mut states,
                    actor,
                    session,
                    command.command_id,
                    (effect, vintage_bonus),
                    self.owner_ms(),
                );
            }
            if let Some(Effect::Food {
                speech: Some(speech),
                ..
            }) = effect
                && !states.is_dead(actor)
            {
                self.states
                    .chat
                    .publish_quest_speech(&runtime, actor, session, speech);
            }
            if kind == ItemUseKind::PromotionScroll {
                self.states
                    .chat
                    .push_quest_feedback(session, &PROMOTION_SCROLL.success);
            }
            if kind == ItemUseKind::PremiumScroll {
                self.states
                    .chat
                    .push_quest_feedback(session, premium_scroll::ACTIVATED);
                if let Ok(at) = runtime.read_actor_position(actor) {
                    states.sounds.record_item_effect(
                        &runtime,
                        actor,
                        at.position(),
                        super::character_home_town::TELEPORT_EFFECT,
                        false,
                    );
                }
            }
        }
        if disposition == UseDisposition::Committed && matches!(kind, ItemUseKind::Potion) {
            *utterance = Some(PotionUtterance::Restore);
        }
        if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
            if wealth {
                gate.settle_consumable(command.command_id, disposition, &reserved);
            } else {
                gate.settle(
                    command.command_id,
                    disposition,
                    if ambiguous { &reserved } else { &[] },
                );
            }
            gate.last_utterance = *utterance;
        }
        if !scroll {
            self.complete_consumable(command, disposition);
        }
        if scroll {
            // Publish the proven result only after releasing the gate. A cancellation
            // before this point leaves the pending receipt available for resume.
            if disposition == UseDisposition::Committed {
                if let Ok(id) = crate::foundation::CommandId::new(command.command_id) {
                    let reference = crate::foundation::CommandRef::new(session, id);
                    self.states
                        .command_ingress
                        .complete_item_use(reference, disposition);
                }
            } else {
                self.mark_use_receipt(command, None);
            }
        }
        Ok(disposition)
    }

    /// A carried temporary portal (`quest_callbacks::temporary_portal`) opens at the user.
    async fn carried_portal(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: [u8; 16],
        item: &InventoryItem,
    ) -> Option<Result<UseDisposition, UseDisposition>> {
        let rule = super::quest_callbacks::temporary_portal::CARRIED_PORTALS
            .iter()
            .find(|rule| rule.item == item.definition.production_key)?;
        let fence = match command.item_fence {
            Some(fence) => fence,
            None => return Some(Err(UseDisposition::Rejected)),
        };
        let session = command.game_session_id;
        let result: Result<UseDisposition, UseDisposition> = async {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| UseDisposition::Rejected)?;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(|_| UseDisposition::Rejected)?;
            if fence.game_session_id != session
                || fence.runtime_scope != actor.runtime_scope()
                || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                || fence.scope_ownership_generation != actor.scope_generation()
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || !lease.accepts_generation(fence.character_lease_generation)
                || !states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !self.states.player_trades.physical(session, Some(source))
            {
                return Err(UseDisposition::Rejected);
            }
            let at = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                .ok_or(UseDisposition::Rejected)?;
            let definition = &item.definition;
            if index
                .definition_ref(
                    &definition.family,
                    &definition.production_key,
                    &definition.revision_ref,
                )
                .is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            let gate = states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            if let Some((id, result)) = gate.last
                && id == command.command_id
            {
                return Ok(result);
            }
            if gate.in_flight_since_ms.is_some() || gate.unspendable.contains(&source) {
                return Err(UseDisposition::Rejected);
            }
            let disposition = rule.open(self, index, session, at.position());
            gate.settle(command.command_id, disposition, &[]);
            if disposition == UseDisposition::Committed {
                states.owner_wake.notify_one();
            }
            Ok(disposition)
        }
        .await;
        Some(result)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// I10a: drink from a carried fluid container (Crystal 201189f8
    /// `data/scripts/actions/items/fluids.lua:48-65`, the use on oneself). An empty one is
    /// `NothingToUse` ("It is empty."); otherwise the container is emptied by
    /// `commit_item_fluid` and only a known commit applies the fluid's effect.
    async fn drink(
        &self,
        permit: SpellLanePermit,
        actor: ExactActorRef,
        command: &UseCommand,
        fence: CurrentCharacterItemFence,
        change: ItemFluidChange,
    ) -> Result<UseDisposition, UseDisposition> {
        let fluid = change.fluid_before;
        if fluid == 0 {
            return Err(UseDisposition::NothingToUse);
        }
        let request = ItemFluidRequest {
            command_id: command.command_id,
            transaction_id: crate::operator_files::uuid_v7()
                .map_err(|_| UseDisposition::Rejected)?,
            change,
            other: None,
        };
        let dawnport = if fluid == FLUIDS.poison {
            let town = self
                .root
                .read_poison_drink_home_town(self.character, self.holder, fence)
                .await
                .map_err(|_| UseDisposition::Rejected)?;
            town.or_else(|| self.bundle_map()?.overlay.base().subareas.default_town)
                == Some(FLUIDS.dawnport_town)
        } else {
            false
        };
        self.commit_fluid(
            actor,
            command,
            fence,
            request,
            Some((drink_effect(fluid, dawnport), permit)),
        )
        .await
    }

    /// I10a: use a carried fluid container on another carried one (Crystal `fluids.lua:39-48`):
    /// a filled one pours into an empty one, an empty one fills from a filled one. `None` when
    /// either item is not a carried fluid container, so other use-with owners may take it.
    pub(super) async fn pour_fluid(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: ItemKey,
    ) -> Option<UseOutcome> {
        let (ItemKey::Instance(source), ItemKey::Instance(target)) = (source, target) else {
            return None;
        };
        let native = self.active_generation?.native_gameplay()?;
        let disposition = match self
            .pour_fluid_between(actor, &command, native, source, target)
            .await
        {
            Some(Ok(disposition) | Err(disposition)) => disposition,
            None => return None,
        };
        Some(UseOutcome {
            disposition,
            committed: None,
            earned: EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance: None,
            refusal_detail: None,
        })
    }

    /// I10a production USE_WITH owner for a map fluid source or ordinary ground object.
    pub(super) async fn use_fluid_map(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let ItemKey::Instance(source) = source else {
            return None;
        };
        let fence = command.item_fence?;
        let native = self.active_generation?.native_gameplay()?;
        let inventory = self.use_inventory(fence).await.ok()?;
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Some(UseOutcome::rejected());
        };
        let backpack = inventory.backpack.as_ref()?;
        let entry = backpack
            .entries
            .iter()
            .chain(inventory.nested.iter().map(|(_, e)| e))
            .find(|e| e.item.item_instance_id == source)?;
        if !record(native, &entry.item.definition)
            .is_some_and(|r| matches!(r.semantics.fluid, ReferenceItemField::Known(_)))
        {
            return None;
        }
        let placement = target.placement.clone();
        let base_target_item = {
            let mut runtime = self.runtime.lock().await;
            let at = super::bundle_map_position(&mut runtime, self.movement_cells(), actor)?;
            let facts = at.map.facts.pinned();
            let map = super::world_map::MapViewSource {
                overlay: &at.map.overlay,
                facts: &facts,
                content_generation: at.content_generation,
                reset_epoch: self.reset_epoch,
            };
            let resolved =
                super::world_map::resolve_map_target(&map, &target, |_| None::<()>).ok()?;
            if !fluid_map_target_in_range(
                at.at.x,
                at.at.y,
                at.at.floor,
                i32::from(resolved.pos.x),
                i32::from(resolved.pos.y),
                i16::from(resolved.pos.floor),
            ) {
                return Some(UseOutcome {
                    disposition: UseDisposition::TooFar,
                    ..UseOutcome::rejected()
                });
            }
            let tile =
                crate::map::view::compose_tile(&at.map.overlay, &facts, resolved.pos).ok()??;
            tile.entries
                .iter()
                .find(|entry| {
                    entry.source.key()
                        == crate::map::view::MapEntryKey::Base(resolved.placement_key)
                })
                .and_then(|entry| match entry.facts.definition {
                    MapDefinition::Item(reference) => {
                        let index = native.item_index()?;
                        let definition = super::item_look::typed_definition(index, reference)?;
                        definition
                            .production_key
                            .strip_prefix("oteryn:item.tibia.i")?
                            .parse::<u32>()
                            .ok()
                    }
                    _ => None,
                })
        };
        // Only read durable splash objects after the complete map target/range validation.
        // Refused USE_WITH commands must not mutate (or otherwise refresh) map state.
        let splashes = self
            .root
            .refresh_item_fluid_splashes(
                self.character,
                *world_id.as_bytes(),
                *channel_id.as_bytes(),
            )
            .await
            .ok()?;
        let target_item = splashes
            .iter()
            .find(|splash| splash.placement == placement)
            .map(|splash| splash.splash_item_id)
            .or(base_target_item)?;
        let before = inventory.fluids.get(&source).copied().unwrap_or(0);
        let (after, splash) = if before == 0 {
            (fluid_source_subtype(target_item)?, None)
        } else {
            if fluid_source_subtype(target_item).is_some() {
                return Some(UseOutcome {
                    disposition: UseDisposition::NothingToUse,
                    ..UseOutcome::rejected()
                });
            }
            // Crystal 201189f8 data/scripts/actions/items/fluids.lua:66-81; the first stage of
            // 2886 lasts 45 seconds (imports/canary/items-xml/items.xml:6170-6181).
            (
                0,
                Some(ItemFluidSplash {
                    placement,
                    fluid_subtype: before,
                    splash_item_id: GROUND_FIELDS.splash_id,
                    lifetime_millis: GROUND_FIELDS.splash_ms,
                }),
            )
        };
        let transaction_id = crate::operator_files::uuid_v7().ok()?;
        let request = ItemFluidRequest {
            command_id: command.command_id,
            transaction_id,
            change: ItemFluidChange {
                item_instance_id: source,
                definition: entry.item.definition.clone(),
                fluid_before: before,
                fluid_after: after,
            },
            other: None,
        };
        let disposition = self
            .commit_fluid_at(actor, &command, fence, request, splash, None)
            .await
            .unwrap_or_else(|d| d);
        Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        })
    }

    pub(super) async fn settle_pending_stamina_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        if !self
            .states
            .spell_states
            .lock()
            .await
            .item_uses
            .stamina_extension_pending(actor, session)
        {
            return true;
        }
        let Ok(_permit) = self.spell_lane_permit().await else {
            return false;
        };
        let pending = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let Some(gate) = states.item_uses.gate(&runtime, actor, session) else {
                return false;
            };
            gate.stamina_pending.clone()
        };
        let Some(request) = pending else {
            return true;
        };
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return false;
        };
        self.finish_stamina_extension(actor, fence.item_fence(), *request)
            .await
            .is_ok()
    }

    async fn finish_stamina_extension(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        pending: RetainedStaminaExtension,
    ) -> Result<UseDisposition, UseDisposition> {
        let RetainedStaminaExtension { request, wire } = pending;
        let ItemUseKind::StaminaExtension { minutes_before, .. } = request.kind else {
            return Err(UseDisposition::Rejected);
        };
        let session = fence.game_session_id;
        let id = request.command_id;
        let source = request.source_item_instance_id;
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        slot.observe_loop_training();
        let commit =
            self.root
                .commit_item_use_with_wire(self.character, self.holder, fence, request, wire);
        let bound = Duration::from_millis(ITEMUSE0_RL_04_AMBIGUOUS_MS);
        let result = tokio::time::timeout(bound, commit).await;
        #[cfg(test)]
        let result = if matches!(result, Ok(Ok(ItemUseOutcome::Written { .. })))
            && LOSE_STAMINA_ACK.try_with(|lose| lose.replace(false)) == Ok(true)
        {
            Ok(Err(ItemUseError::Unavailable(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            )))
        } else {
            result
        };
        let disposition = match result {
            Ok(Ok(_)) => UseDisposition::Committed,
            Ok(Err(ItemUseError::StaleState)) => UseDisposition::StaleState,
            Ok(Err(ItemUseError::Cooldown)) => UseDisposition::Exhausted,
            Ok(Err(ItemUseError::Unavailable(_))) | Err(_) => return Err(UseDisposition::Rejected),
            Ok(Err(_)) => UseDisposition::Rejected,
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
            if let Ok(command) = crate::foundation::CommandId::new(id) {
                let reference = crate::foundation::CommandRef::new(session, command);
                if (self.states.command_ingress.pending(reference)
                    || self.states.command_ingress.reconcilable(reference))
                    && self
                        .states
                        .command_ingress
                        .complete_item_use(reference, disposition)
                        .is_none()
                {
                    return Err(UseDisposition::Rejected);
                }
            }
            gate.stamina_pending = None;
            gate.unspendable.retain(|item| *item != source);
            gate.settle(id, disposition, &[]);
            // A retained request may be acknowledged by replay. Only its live pending owner
            // publishes the gain; historical reads on their own never update live stamina.
            if disposition == UseDisposition::Committed {
                states.publish_stamina_extension(
                    &runtime,
                    actor,
                    session,
                    minutes_before,
                    stamina_extension_after(minutes_before),
                );
            }
        }
        Ok(disposition)
    }

    async fn pour_fluid_between(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        native: &NativeGameplayState,
        source: [u8; 16],
        target: [u8; 16],
    ) -> Option<Result<UseDisposition, UseDisposition>> {
        let Some(fence) = command.item_fence else {
            return Some(Err(UseDisposition::Rejected));
        };
        let inventory = match self.use_inventory(fence).await {
            Ok(inventory) => inventory,
            Err(_) => return Some(Err(UseDisposition::Rejected)),
        };
        let carried = |id: [u8; 16]| {
            let backpack = inventory.backpack.as_ref()?;
            let entry = backpack
                .entries
                .iter()
                .chain(inventory.nested.iter().map(|(_, entry)| entry))
                .find(|entry| entry.item.item_instance_id == id)?;
            let record = record(native, &entry.item.definition)?;
            matches!(record.semantics.fluid, ReferenceItemField::Known(_)).then(|| {
                let fluid = inventory.fluids.get(&id).copied().unwrap_or(0);
                (entry.item.definition.clone(), fluid)
            })
        };
        let ((source_definition, from), (target_definition, to)) =
            (carried(source)?, carried(target)?);
        if source == target {
            return Some(Err(UseDisposition::NothingToUse));
        }
        // Only a whole move between a filled and an empty container is modelled; pouring onto
        // the ground (`fluids.lua:66-81`, pool 2886) is not (`PARITY_PENDING`).
        let fluid = match (from, to) {
            (0, 0) => return Some(Err(UseDisposition::NothingToUse)),
            (0, fluid) | (fluid, 0) => fluid,
            _ => return Some(Err(UseDisposition::Rejected)),
        };
        let change = |item, definition, before| ItemFluidChange {
            item_instance_id: item,
            definition,
            fluid_before: before,
            fluid_after: if before == 0 { fluid } else { 0 },
        };
        let Ok(transaction_id) = crate::operator_files::uuid_v7() else {
            return Some(Err(UseDisposition::Rejected));
        };
        let request = ItemFluidRequest {
            command_id: command.command_id,
            transaction_id,
            change: change(source, source_definition, from),
            other: Some(change(target, target_definition, to)),
        };
        // Lock order (SPELL-LOCK-2 §1.2): the lane before any Channel guard, as every use.
        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return Some(Err(UseDisposition::Rejected));
        };
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let session = command.game_session_id;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, session) {
                return Some(Err(UseDisposition::Rejected));
            }
            let Some(gate) = states.item_uses.gate(&runtime, actor, session) else {
                return Some(Err(UseDisposition::Rejected));
            };
            if let Err(disposition) = gate.admit(command.command_id, self.owner_ms()) {
                return Some(Err(disposition));
            }
        }
        Some(
            self.commit_fluid(actor, command, fence, request, None)
                .await,
        )
    }

    /// PREPARE, commit and settle of one fluid command; only a known commit applies `restore`.
    async fn commit_fluid(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        drink: Option<(DrinkEffect, SpellLanePermit)>,
    ) -> Result<UseDisposition, UseDisposition> {
        self.commit_fluid_at(actor, command, fence, request, None, drink)
            .await
    }

    async fn commit_fluid_at(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        splash: Option<ItemFluidSplash>,
        drink: Option<(DrinkEffect, SpellLanePermit)>,
    ) -> Result<UseDisposition, UseDisposition> {
        let session = command.game_session_id;
        let reserved: Vec<_> = fluid_sources(&request).collect();
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let gate = states.item_uses.gate(&runtime, actor, session);
            let gate = gate.ok_or(UseDisposition::Rejected)?;
            if reserved.iter().any(|id| gate.unspendable.contains(id)) {
                return Err(UseDisposition::StaleState);
            }
            gate.start_drink(self.owner_ms())?;
            gate.unspendable.extend_from_slice(&reserved);
        }
        let splash_cue = splash.as_ref().and_then(|splash| {
            let (digest, key) = splash.placement.split_at_checked(32)?;
            let map = self.bundle_map()?;
            if digest != map.overlay.base().digest() {
                return None;
            }
            let (at, _) = crate::map::view::placement_of(u64::from_be_bytes(key.try_into().ok()?))?;
            Some((map, at, splash.fluid_subtype))
        });
        let (effect, mut permit) = match drink {
            Some((effect, permit)) => (Some(effect), Some(permit)),
            None => (None, None),
        };
        self.retain_consumable(
            *command,
            fence,
            ConsumableReceipt::Fluid(request.clone(), effect.clone()),
        );
        let wire = original_consumable_wire(*command);
        let commit = self.root.commit_item_fluid_with_wire(
            self.character,
            self.holder,
            fence,
            request.clone(),
            splash,
            wire.clone(),
        );
        #[cfg(test)]
        let commit = async {
            if STALL_NEXT_CONSUMABLE_ACK.replace(false) {
                return crate::durability::with_stalled_commit_response(commit)
                    .await
                    .0;
            }
            commit.await
        };
        // The durability pass classifies its own deadline. Dropping it here could
        // race the receipt read against a still-running COMMIT.
        let (disposition, apply_drink) = match commit.await {
            Ok(ItemFluidOutcome::Written) => (UseDisposition::Committed, true),
            Ok(ItemFluidOutcome::AlreadyCommitted) => (UseDisposition::Committed, false),
            Err(ItemUseError::StaleState) => (UseDisposition::StaleState, false),
            Err(error) if drome_cube::item_use_commit_unknown(&error) => {
                drop(permit.take());
                let retry = super::AdmissionRetryBudget::for_command(self.root);
                let receipt = super::item_craft::retry_item_use_holder(&retry, async || {
                    self.root
                        .read_item_fluid_receipt(
                            self.character,
                            fence,
                            request.clone(),
                            wire.clone(),
                        )
                        .await
                })
                .await;
                #[cfg(test)]
                let receipt = fail_consumable_lookup(receipt);
                match ConsumableSettlement::from(receipt) {
                    ConsumableSettlement::Committed => {
                        if effect.is_some() {
                            permit = self.optional_spell_lane_permit().await;
                            if permit.is_none() {
                                super::command_write::record_unresolved();
                                return Err(UseDisposition::Rejected);
                            }
                        }
                        (UseDisposition::Committed, true)
                    }
                    ConsumableSettlement::NotCommitted => (UseDisposition::Rejected, false),
                    ConsumableSettlement::IssuedUnknown => {
                        super::command_write::record_unresolved();
                        return Err(UseDisposition::Rejected);
                    }
                }
            }
            Err(error) => {
                if let ItemUseError::Unavailable(error) = error {
                    super::command_write::record_use_error(&error);
                }
                (UseDisposition::Rejected, false)
            }
        };
        if apply_drink && let Some((map, at, subtype)) = splash_cue {
            self.publish_quest_ground_add(map, at, None, subtype);
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if apply_drink && let Some(effect) = effect {
            if !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            {
                super::command_write::record_unresolved();
                return Err(UseDisposition::Rejected);
            }
            self.apply_drink_effect(
                &runtime,
                &mut states,
                actor,
                *command,
                &request.change.definition,
                effect,
            );
        }
        if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
            gate.settle_consumable(command.command_id, disposition, &reserved);
        }
        self.complete_consumable(*command, disposition);
        Ok(disposition)
    }
}

#[cfg(test)]
fn fail_consumable_lookup(receipt: Result<bool, ItemUseError>) -> Result<bool, ItemUseError> {
    if FAIL_NEXT_CONSUMABLE_LOOKUP.replace(false) {
        return Err(ItemUseError::Unavailable(
            crate::durability::DurabilityError::Unavailable,
        ));
    }
    receipt
}

fn fluid_sources(request: &ItemFluidRequest) -> impl Iterator<Item = [u8; 16]> {
    std::iter::once(request.change.item_instance_id)
        .chain(request.other.as_ref().map(|other| other.item_instance_id))
}

fn original_consumable_wire(command: UseCommand) -> Vec<u8> {
    let Ok(id) = CommandId::new(command.command_id) else {
        return Vec::new();
    };
    super::connection::original_wire(
        CommandRef::new(command.game_session_id, id),
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
    )
    .unwrap_or_default()
}

fn fluid_map_target_in_range(ax: i32, ay: i32, af: i16, tx: i32, ty: i32, tf: i16) -> bool {
    af == tf && ax.abs_diff(tx) <= 1 && ay.abs_diff(ty) <= 1
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod fluid_map_tests {
    use super::*;

    #[test]
    fn consumable_commit_uncertainty_includes_holder_return_failure() {
        use crate::durability::DurabilityError;

        for error in [
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::RootPassDeadlineExceeded,
            DurabilityError::RootTaskFailed,
            DurabilityError::InvalidStoredState,
        ] {
            assert!(drome_cube::item_use_commit_unknown(
                &ItemUseError::Unavailable(error)
            ));
        }
        for error in [
            DurabilityError::Unavailable,
            DurabilityError::CommitRejected,
            DurabilityError::CommitTransactionTimeout,
        ] {
            assert!(!drome_cube::item_use_commit_unknown(
                &ItemUseError::Unavailable(error)
            ));
        }
    }

    #[test]
    fn srv9b_native_fluid_namespace_matches_shop_craft_and_drinking() {
        assert!(drink_restore(7).is_none(), "oil cannot restore mana");
        assert!(matches!(
            drink_restore(10),
            Some(ReferencePotionRestore {
                resource: ReferenceRestoreResource::Mana,
                min: 50,
                max: 150,
            })
        ));
        assert!(matches!(
            drink_restore(11),
            Some(ReferencePotionRestore {
                resource: ReferenceRestoreResource::Health,
                min: 60,
                max: 60,
            })
        ));
        for (source, subtype) in [
            (2098, 6),
            (2522, 12),
            (2521, 2),
            (391, 4),
            (4848, 13),
            (2520, 3),
        ] {
            assert_eq!(fluid_source_subtype(source), Some(subtype));
        }
    }

    #[test]
    fn fluid_map_use_refuses_distant_and_other_floor_targets() {
        assert!(fluid_map_target_in_range(10, 10, 7, 10, 10, 7));
        assert!(!fluid_map_target_in_range(10, 10, 7, 12, 10, 7));
        assert!(!fluid_map_target_in_range(10, 10, 7, 10, 10, 8));
    }
}

/// Crystal 201189f8 `data-global/scripts/actions/other/fluids.lua:151-153` copies
/// the target's `items.xml` `fluidsource`, in the modern Item subtype namespace.
/// These are the source objects present in the pinned donor XML used by Oteryn.
fn fluid_source_subtype(id: u32) -> Option<u8> {
    FLUIDS
        .sources
        .iter()
        .find_map(|&(lo, hi, fluid)| (lo..=hi).contains(&id).then_some(fluid))
}

/// Crystal `data-global/scripts/actions/other/fluids.lua:130-135` drink effects.
fn drink_restore(fluid: u8) -> Option<ReferencePotionRestore> {
    FLUIDS
        .restores
        .iter()
        .find(|(id, _)| *id == fluid)
        .map(|(_, restore)| restore.clone())
}

fn drink_effect(fluid: u8, dawnport: bool) -> DrinkEffect {
    DrinkEffect {
        restore: drink_restore(fluid),
        condition: match fluid {
            id if FLUIDS.drunk.contains(&id) => Some(DrinkCondition::Drunk),
            id if id == FLUIDS.poison => Some(DrinkCondition::Poison { dawnport }),
            _ => None,
        },
    }
}

impl DrinkCondition {
    fn definition(&self, health: u32) -> Option<ConditionDefinition> {
        match self {
            Self::Drunk => ConditionDefinition::new(
                "crystal:fluid.drunk",
                1,
                crate::domain::condition::ConditionValues::TimedStatus {
                    kind: crate::domain::condition::StatusKind::Drunk,
                    duration_ms: FLUIDS.drunk_ms,
                },
            ),
            // Crystal 201189f8 data-global/scripts/actions/other/fluids.lua:48-87.
            Self::Poison { dawnport } => {
                let maximum = if *dawnport {
                    health
                        .checked_sub(FLUIDS.dawnport_reserve)?
                        .min(FLUIDS.poison_max)
                } else {
                    FLUIDS.poison_max
                };
                if maximum == 0 {
                    return None;
                }
                let initial = if maximum < FLUIDS.poison_threshold {
                    maximum.isqrt()
                } else {
                    FLUIDS.poison_initial
                };
                ConditionDefinition::new_damage_schedule(
                    "crystal:fluid.poison",
                    1,
                    crate::domain::condition::DotElement::Poison,
                    DamageSchedule::Decreasing {
                        minimum: FLUIDS.poison_min.min(maximum),
                        maximum,
                        initial: Some(initial),
                        interval_ms: FLUIDS.poison_interval_ms,
                        delayed: true,
                    },
                )
            }
        }
    }
}

fn apply_drink_condition(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
    condition: &DrinkCondition,
    now_us: u64,
) {
    if states.is_dead(actor) {
        return;
    }
    let Some(current) = states.get(runtime, actor, session) else {
        return;
    };
    let Some(definition) = condition.definition(current.vitals().health) else {
        return;
    };
    let mut next = current.clone();
    let mut conditions = current.owned_conditions().clone();
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let facts = ApplicationFacts {
        now: now_us,
        base_speed: u16::try_from(current.owned_base_speed()).unwrap_or(u16::MAX),
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes(occurrence(actor, session, command_id)),
    };
    let applied = if definition.source_damage_schedule().is_some() {
        conditions.apply_forced_self_damage_schedule(&definition, &facts)
    } else {
        conditions.apply(&definition, None, ConditionSourceKind::SelfUse, &[], &facts)
    };
    if applied.is_ok()
        && next
            .apply_batch_conditions(current.owned_conditions(), &conditions)
            .is_ok()
        && next.advance_batch_revision().is_ok()
    {
        let _ = states.commit(runtime, actor, session, next);
    }
}

fn unix_ms() -> Result<i64, ()> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ())?;
    i64::try_from(elapsed.as_millis()).map_err(|_| ())
}

/// The content record of exactly `definition`, as `generation_item_facts` resolves it.
fn record<'n>(
    native: &'n NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<&'n ItemProfileRecord> {
    native
        .item_policy(&definition.production_key, &definition.revision_ref)
        .map(|policy| policy.record())
        .filter(|record| production_ref(record) == *definition)
}

fn production_ref(record: &ItemProfileRecord) -> TypedDefinitionRef {
    let production = &record.production_definition;
    TypedDefinitionRef {
        family: production.family.clone(),
        production_key: production.production_key.clone(),
        revision_ref: production.revision_ref.clone(),
    }
}

/// The flask output (§4.1): a compatible stack with room, else a fresh entry, else `Missing`
/// (`PARITY_PENDING` until ITEM-MOVE-2b). `None` when content names no flask.
fn flask_plan(
    native: &NativeGameplayState,
    inventory: &ItemUseInventory,
    source: &InventoryItem,
    flask: &ReferenceItemField<ReferenceItemTarget>,
) -> Result<ItemUseFlaskPlan, UseDisposition> {
    let target = match flask {
        ReferenceItemField::NotApplicable => return Ok(ItemUseFlaskPlan::None),
        ReferenceItemField::Known(target) => target,
        _ => return Err(UseDisposition::NothingToUse),
    };
    let definition = native
        .item_policy(&target.key, &target.revision)
        .map(|policy| production_ref(policy.record()))
        .ok_or(UseDisposition::NothingToUse)?;
    inventory
        .plan_flask_for_item(source, definition, || crate::operator_files::uuid_v7().ok())
        .map_err(|_| UseDisposition::Rejected)
}

/// Whether a character of `vocation` can ever use this item. A level it has yet to reach does not
/// count, and an item without a stated vocation is for everyone.
pub(super) fn usable_by_vocation(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
    vocation: Vocation,
) -> bool {
    let Some(record) = record(native, definition) else {
        return true;
    };
    match &record.semantics.use_requirements {
        ReferenceItemField::Known(ReferenceItemUseRequirements {
            vocations: ReferenceItemField::Known(vocations),
            ..
        }) => vocations.contains(&base_vocation(vocation)),
        _ => true,
    }
}

/// Level, magic level and vocation from content (§6.2). A value content does not know is not
/// enforced (`PARITY_PENDING`: food carries none); a conflicting one fails closed.
fn requirements_met(
    requirements: &ReferenceItemField<ReferenceItemUseRequirements>,
    facts: CharacterCastFacts,
) -> bool {
    fn holds<T>(field: &ReferenceItemField<T>, check: impl FnOnce(&T) -> bool) -> bool {
        match field {
            ReferenceItemField::Known(value) => check(value),
            ReferenceItemField::Conflict => false,
            ReferenceItemField::Unknown | ReferenceItemField::NotApplicable => true,
        }
    }
    holds(requirements, |requirements| {
        holds(&requirements.min_level, |min| {
            facts.level >= u32::from(*min)
        }) && holds(&requirements.min_magic_level, |min| {
            facts.magic_level >= u32::from(*min)
        }) && holds(&requirements.vocations, |vocations| {
            vocations.contains(&base_vocation(facts.vocation))
        })
    })
}

const fn base_vocation(vocation: Vocation) -> ReferenceBaseVocation {
    match vocation {
        Vocation::None => ReferenceBaseVocation::None,
        Vocation::Druid | Vocation::ElderDruid => ReferenceBaseVocation::Druid,
        Vocation::Sorcerer | Vocation::MasterSorcerer => ReferenceBaseVocation::Sorcerer,
        Vocation::Knight | Vocation::EliteKnight => ReferenceBaseVocation::Knight,
        Vocation::Paladin | Vocation::RoyalPaladin => ReferenceBaseVocation::Paladin,
        Vocation::Monk | Vocation::ExaltedMonk => ReferenceBaseVocation::Monk,
    }
}

/// PRIMARY COMMIT of the effect after a known commit (§5). An actor that died or left meanwhile
/// gets nothing and the unit stays spent. A potion's restore is drawn from the owner stream bound
/// to the CommandRef and committed by the same health/mana credit primitives the spell pipeline
/// uses (`HealingOrigin::ItemUse` marks it outside Sustain's qualified scope: no stance scales it).
fn apply_effect(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
    (effect, vintage_bonus): (&Effect, bool),
    now_ms: u64,
) {
    match effect {
        Effect::Food { seconds, .. } => {
            // Checked FULL at PREPARE; with one use in flight it cannot have filled since.
            if *seconds > 0 {
                let _ = states.apply_food(runtime, actor, session, *seconds, now_ms);
            }
        }
        Effect::Potion { restores, percent } => {
            let root =
                GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
            let decision = DecisionOccurrenceId::from_bytes(occurrence(actor, session, command_id));
            for (index, restore) in (0_u64..).zip(restores) {
                let value = deterministic_decision_u64(&root, decision, "item.use.draw", index)
                    .unwrap_or(0);
                let drawn = crate::spell::uniform_draw(
                    value,
                    i64::from(restore.min),
                    i64::from(restore.max),
                );
                let amount = crate::durability::world_event::vintage::restore(
                    u64::try_from(drawn).unwrap_or(0).saturating_mul(*percent) / 100,
                    vintage_bonus,
                );
                let _ = match restore.resource {
                    ReferenceRestoreResource::Health => {
                        states.apply_health_gain(runtime, actor, session, amount)
                    }
                    ReferenceRestoreResource::Mana => {
                        states.apply_mana_gain(runtime, actor, session, amount)
                    }
                };
            }
        }
    }
}

/// The occurrence of one item use, bound to its CommandRef and actor like a spell cast's.
fn occurrence(actor: ExactActorRef, session: GameSessionId, command_id: u64) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(b"oteryn:item-use-occurrence:v1")
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A plain food or potion directly in the main backpack has its own writer and
    /// custody check, so no unrelated event, quest or cosmetic receipt is read first.
    pub(super) async fn use_backpack_consumable_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        definition: NonZeroU32,
        handle: NonZeroU64,
    ) -> Option<UseOutcome> {
        let native = self.active_generation?.native_gameplay()?;
        let plain = {
            let runtime = self.runtime.lock().await;
            let (key, revision) =
                super::item_ref_admission::pinned_index(&runtime, self.active_generation)?
                    .definition_at(definition)?;
            !crate::durability::item_use::gourmet::is_gourmet_key(key)
                && Concoction::from_production_key(key).is_none()
                && promotion_scroll::points("Item", key).is_none()
                && !is_premium_scroll("Item", key)
                && native.item_policy(key, revision).is_some_and(|policy| {
                    match &policy.record().semantics.consumption {
                        ReferenceItemField::Known(ReferenceItemConsumption::Food(food)) => {
                            food.regeneration_seconds > 0
                        }
                        ReferenceItemField::Known(ReferenceItemConsumption::Potion(_)) => true,
                        _ => false,
                    }
                })
        };
        if !plain {
            return None;
        }
        Some(
            self.use_carried_item(actor, command, UseSource::Handle(item), Some(handle))
                .await,
        )
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::content::ReferenceUseEnforcementMode;

    fn limit(id: &str) -> u64 {
        let registry: serde_json::Value =
            serde_json::from_str(oteryn_protocol_oteryn::RESOURCE_LIMITS_REGISTRY_JSON)
                .expect("registry");
        let entries = registry["entries"].as_array().expect("entries");
        let entry = entries.iter().find(|entry| entry["id"] == id).expect(id);
        entry["hard_maximum"].as_u64().expect("hard maximum")
    }

    #[test]
    fn drinking_restores_only_mana_and_life_fluid() {
        let restore = |fluid| drink_restore(fluid).map(|r| (r.resource, r.min, r.max));
        for fluid in 0..=20 {
            let expected = match fluid {
                10 => Some((ReferenceRestoreResource::Mana, 50, 150)),
                11 => Some((ReferenceRestoreResource::Health, 60, 60)),
                _ => None,
            };
            assert_eq!(restore(fluid), expected, "modern fluid subtype {fluid}");
        }
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.start_drink(10), Ok(()));
        assert_eq!(gate.start_drink(11), Err(UseDisposition::Exhausted));
        gate.settle(1, UseDisposition::Committed, &[]);
        assert_eq!(gate.start_drink(12), Ok(()));
    }

    #[test]
    fn the_limits_match_their_registered_rows() {
        assert_eq!(
            limit("ITEMUSE0-RL-01"),
            ITEMUSE0_RL_01_USES_PER_SECOND as u64
        );
        assert_eq!(limit("ITEMUSE0-RL-04"), ITEMUSE0_RL_04_AMBIGUOUS_MS);
        assert_eq!(
            limit("BAGS0-RL-07"),
            oteryn_gameplay_items::hotkey_search::HOTKEY_ITEMS_MAX as u64
        );
    }

    #[test]
    fn rl_01_admits_five_uses_per_second_and_the_sixth_is_exhausted() {
        let mut gate = ItemUseGate::default();
        for command in 1..=5 {
            assert_eq!(gate.admit(command, 100 + command), Ok(()));
        }
        assert_eq!(gate.admit(6, 999), Err(UseDisposition::Exhausted));
        assert_eq!(gate.admit(7, 1_100), Err(UseDisposition::Exhausted));
        assert_eq!(gate.admit(8, 1_101), Ok(()));
    }

    #[test]
    fn cooldowns_start_at_prepare_and_survive_a_failed_commit() {
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.start(ItemUseKind::Potion, 0), Ok(()));
        gate.settle(1, UseDisposition::StaleState, &[]);
        assert_eq!(
            gate.start(ItemUseKind::Potion, 999),
            Err(UseDisposition::Exhausted)
        );
        // Food has its own cooldown.
        assert_eq!(gate.start(ItemUseKind::Food, 999), Ok(()));
        gate.settle(2, UseDisposition::Committed, &[]);
        assert_eq!(
            gate.start(ItemUseKind::Food, 1_198),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.start(ItemUseKind::Potion, 1_000), Ok(()));
        gate.settle(3, UseDisposition::Committed, &[]);
        assert_eq!(gate.start(ItemUseKind::Food, 1_199), Ok(()));
    }

    #[test]
    fn house_handoff_keeps_use_deadlines_and_rate_but_not_the_old_command_memo() {
        let (_, actor, source) = super::super::actor_spell::tests::runtime_with_player(144);
        let destination =
            GameSessionId::decode(&[0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 199])
                .expect("destination");
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.admit(7, 10), Ok(()));
        assert_eq!(gate.start(ItemUseKind::Potion, 10), Ok(()));
        gate.settle(7, UseDisposition::Committed, &[]);
        let mut gates = ItemUseGates(vec![(actor, source, gate)]);
        assert!(gates.house_transfer_ready(actor, source, destination));
        gates.move_house(actor, source, destination);
        assert_eq!(gates.0[0].1, destination);
        let gate = &mut gates.0[0].2;
        // A real new GameSession may reuse command7, but cannot escape the
        // original source's cooldown or per-actor rate window.
        assert_eq!(gate.admit(7, 20), Ok(()));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 20),
            Err(UseDisposition::Exhausted)
        );
        for command in 8..=10 {
            assert_eq!(gate.admit(command, 20), Ok(()));
        }
        assert_eq!(gate.admit(11, 20), Err(UseDisposition::Exhausted));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 1_009),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.start(ItemUseKind::Potion, 1_010), Ok(()));
        assert!(
            !gates.house_transfer_ready(actor, destination, source),
            "an unresolved physical use cannot change its original authority"
        );
    }

    #[test]
    fn one_use_is_in_flight_and_an_ambiguous_commit_holds_it_for_rl_04() {
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.admit(1, 0), Ok(()));
        assert_eq!(gate.start(ItemUseKind::Food, 0), Ok(()));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 0),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.admit(2, 10), Err(UseDisposition::Exhausted));
        gate.settle(1, UseDisposition::Rejected, &[[7; 16]]);
        assert_eq!(gate.unspendable, vec![[7; 16]]);
        assert_eq!(
            gate.admit(3, ITEMUSE0_RL_04_AMBIGUOUS_MS - 1),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.admit(4, ITEMUSE0_RL_04_AMBIGUOUS_MS), Ok(()));
        assert_eq!(gate.in_flight_since_ms, None);
        // A replay of the last decided command returns its result.
        assert_eq!(gate.admit(1, 5_000), Err(UseDisposition::Rejected));
    }

    fn facts(vocation: Vocation, level: u32) -> CharacterCastFacts {
        CharacterCastFacts {
            vocation,
            level,
            magic_level: 0,
            max_health: 150,
            max_mana: 50,
            max_soul: 100,
        }
    }

    #[test]
    fn requirements_enforce_what_content_knows() {
        let potion = ReferenceItemField::Known(ReferenceItemUseRequirements {
            min_level: ReferenceItemField::Known(50),
            min_magic_level: ReferenceItemField::Unknown,
            vocations: ReferenceItemField::Known(vec![
                ReferenceBaseVocation::Druid,
                ReferenceBaseVocation::Sorcerer,
            ]),
            enforcement_mode: ReferenceUseEnforcementMode::OnUse,
        });
        assert!(requirements_met(&potion, facts(Vocation::ElderDruid, 50)));
        assert!(!requirements_met(
            &potion,
            facts(Vocation::MasterSorcerer, 49)
        ));
        assert!(!requirements_met(&potion, facts(Vocation::EliteKnight, 80)));
        assert!(requirements_met(
            &ReferenceItemField::Unknown,
            facts(Vocation::Monk, 1)
        ));
        assert!(!requirements_met(
            &ReferenceItemField::Conflict,
            facts(Vocation::Monk, 1)
        ));
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_use_crystal_parity_tests.rs"]
mod crystal_parity_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_use_healing_parity_tests.rs"]
mod healing_parity_tests;

#[cfg(test)]
#[allow(clippy::expect_used)]
pub(super) mod item_use_postgres_tests;

impl ItemUseGates {
    pub(super) fn activity_ready(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0
            .iter()
            .filter(|(a, s, _)| *a == actor && *s == session)
            .all(|(_, _, gate)| gate.in_flight_since_ms.is_none() && gate.unspendable.is_empty())
    }
    pub(super) fn reserve_activity(&mut self, count: usize) -> Result<(), ()> {
        self.0.try_reserve(count).map_err(|_| ())
    }
    pub(super) fn reserve_activity_token(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Self, ()> {
        let mut token = Self::default();
        if self.0.iter().any(|(a, s, _)| *a == actor && *s == session) {
            token.reserve_activity(1)?;
        }
        Ok(token)
    }
    pub(super) fn extract_activity(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        token: &mut Self,
    ) {
        if let Some(index) = self
            .0
            .iter()
            .position(|(a, s, _)| *a == actor && *s == session)
        {
            token.0.push(self.0.swap_remove(index));
        }
    }
    pub(super) fn restore_activity(&mut self, token: &mut Self) {
        self.0.append(&mut token.0);
    }
    pub(super) fn commit_activity(
        &mut self,
        token: &mut Self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        for (_, _, mut gate) in token.0.drain(..) {
            // Deadlines/rate history survive. A fresh GameSession has a new CommandId sequence.
            gate.last = None;
            gate.essence_last = None;
            gate.source_last = None;
            self.0.push((actor, session, gate));
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod action_bar_cooldown_tests {
    use super::*;
    #[test]
    fn action_bar_read_preserves_prepare_in_flight_rate_and_expiry() -> Result<(), &'static str> {
        let (runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(0x7b);
        let mut gates = ItemUseGates::default();
        {
            let gate = gates.gate(&runtime, actor, session).ok_or("gate")?;
            gate.admit(1, 0).map_err(|_| "admit")?;
            gate.start(ItemUseKind::Potion, 0).map_err(|_| "prepare")?;
        }
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Other, 500),
            Some(1500)
        );
        gates.gate(&runtime, actor, session).ok_or("gate")?.settle(
            1,
            UseDisposition::Committed,
            &[],
        );
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Potion, 500),
            Some(500)
        );
        for command in 2..=5 {
            gates
                .gate(&runtime, actor, session)
                .ok_or("gate")?
                .admit(command, 100 + command)
                .map_err(|_| "rate")?;
        }
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Food, 105),
            Some(895)
        );
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Other, 1105),
            Some(0)
        );
        Ok(())
    }
}
