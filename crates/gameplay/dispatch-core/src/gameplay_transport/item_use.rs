//! What a consumable command retains until its receipt settles.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidActions {
    pub sources: Vec<(u32, u32, u8)>,
    pub dawnport_town: u32,
    pub drunk: Vec<u8>,
    pub drunk_ms: u32,
    pub poison: u8,
    pub poison_interval_ms: u32,
    pub poison_max: u32,
    pub poison_min: u32,
    pub poison_initial: u32,
    pub poison_threshold: u32,
    pub dawnport_reserve: u32,
    pub restores: Vec<(u8, ReferencePotionRestore)>,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static FLUIDS: std::sync::LazyLock<FluidActions> = std::sync::LazyLock::new(|| {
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

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/use-cooldowns.json"),
    potion_cooldown_ms: u64,
    food_cooldown_ms: u64,
    world_action_ms: u64,
    world_use_with_seconds: u64,
    wheel_action_ms: u64,
);

pub const WORLD_ACTION_MS: u64 = PROFILE.world_action_ms;

pub const WORLD_USE_WITH_SECONDS: u64 = PROFILE.world_use_with_seconds;

pub const WHEEL_ACTION_MS: u64 = PROFILE.wheel_action_ms;

pub mod condition_potions;
pub mod drome_cube;
pub mod from_memory;
pub mod gourmet;
pub mod rotten_essence;
pub mod soul_war_source;

use super::actor_spell::ChannelSpellStates;
use super::connection::UseCommand;
use super::item_view::ItemKey;
use crate::content::native_gameplay::{ItemProfileRecord, NativeGameplayState};
use crate::content::{
    ReferenceBaseVocation, ReferenceItemField, ReferenceItemUseRequirements, ReferencePotionRestore,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::BackpackEntry;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::item_use::ItemUseKind;
use crate::durability::item_use::ItemUseRequest;
use crate::durability::item_use::fluid::ItemFluidRequest;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::{ConditionDefinition, DamageSchedule};
use crate::gameplay_transport::AdmissionOwners;
use crate::spell::Vocation;
use sha2::Digest;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

/// How long a command that needs the stored items waits for the save of the actions before it.
/// It leaves the command time of its own window (`COMMAND_HOLDER_WINDOW`), and a save that is due
/// takes far less.
pub const SAVED_BEFORE_COMMAND: Duration = Duration::from_millis(600);
use oteryn_protocol_oteryn::world_object::UseDisposition;

/// What a known commit applies.
#[derive(Clone)]
pub enum Effect {
    Food {
        seconds: u16,
        speech: Option<&'static str>,
    },
    Potion {
        restores: Vec<ReferencePotionRestore>,
        percent: u64,
    },
}

#[derive(Debug, Clone)]
pub struct DrinkEffect {
    pub restore: Option<ReferencePotionRestore>,
    pub condition: Option<DrinkCondition>,
}

#[derive(Debug, Clone)]
pub enum DrinkCondition {
    Drunk,
    Poison { dawnport: bool },
}

pub struct RetainedConsumable {
    pub fence: CurrentCharacterItemFence,
    pub receipt: ConsumableReceipt,
}

pub enum ConsumableReceipt {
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

impl DrinkCondition {
    pub fn definition(&self, health: u32) -> Option<ConditionDefinition> {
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

/// `ITEMUSE0-RL-01`: item uses per actor per second.
pub const ITEMUSE0_RL_01_USES_PER_SECOND: usize = 5;

/// `ITEMUSE0-RL-04`: the ambiguous-commit bound before the in-flight slot is freed.
pub const ITEMUSE0_RL_04_AMBIGUOUS_MS: u64 = 2_000;

/// Crystal 201189f config.lua.dist:455 / src/lua/creature/actions.cpp:624-627: shared potion delay.
const POTION_COOLDOWN_MS: u64 = PROFILE.potion_cooldown_ms;

/// The `food` cooldown. `PARITY_PENDING`: no official value.
const FOOD_COOLDOWN_MS: u64 = PROFILE.food_cooldown_ms;

/// The item-use state of one present actor; runtime state only (ITEM-USE-0 §9 item 3).
#[derive(Debug, Default)]
pub struct ItemUseGate {
    /// Owner-clock milliseconds at which each cooldown ends. Both start at PREPARE and stay after
    /// a failed commit (§5), a deliberate deviation from Canary. `PARITY_PENDING`.
    pub food_ready_ms: u64,
    pub potion_ready_ms: u64,
    /// The PREPARE time of the one use in flight.
    pub in_flight_since_ms: Option<u64>,
    /// The owner-clock times of the attempts admitted in the last second (`ITEMUSE0-RL-01`).
    recent_ms: Vec<u64>,
    /// The items reserved by a use whose commit is ambiguous: unspendable until reconciliation,
    /// the next admission of the Character, which rereads the durable state (the gate is keyed by
    /// the GameSession and goes with it).
    pub unspendable: Vec<[u8; 16]>,
    /// The last decided CommandId and its result: a replay of it returns that result.
    pub last: Option<(u64, UseDisposition)>,
    pub last_utterance: Option<oteryn_protocol_oteryn::world_object::PotionUtterance>,
    /// The CommandId of the last item move that memory answered.
    last_move: Option<u64>,
    /// The CommandId of the last Quick Loot, and its result when memory answered it.
    last_quick_loot: Option<(u64, Option<Vec<u8>>)>,
    /// The owner-clock times of the moves that memory answered in the last second.
    moves_ms: Vec<u64>,
    /// W09: retain a Cube PREPARE across cancellation/unknown COMMIT, never re-plan it.
    pub cube_pending: Option<Box<drome_cube::PendingCubeUse>>,
    /// Keep the exact stamina and custody plan until the transaction has a known outcome.
    pub stamina_pending: Option<Box<RetainedStaminaExtension>>,
    pub recovered_drink: Option<(u64, TypedDefinitionRef, DrinkEffect)>,
    pub source_pending: Option<Box<soul_war_source::PendingSourceUse>>,
    pub source_last: Option<(u64, [u8; 32], UseDisposition)>,
    pub arbaziloth_rod_last: Option<(u64, [u8; 32], UseDisposition)>,
    pub essence_pending: Option<Box<rotten_essence::PendingEssenceUse>>,
    pub essence_last: Option<(u64, [u8; 32], [u8; 32], UseDisposition)>,
}

impl ItemUseGate {
    /// Admits one attempt before any read: a replay, the one use in flight and `ITEMUSE0-RL-01`.
    pub fn admit(&mut self, command_id: u64, now_ms: u64) -> Result<(), UseDisposition> {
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
    pub fn start(&mut self, kind: ItemUseKind, now_ms: u64) -> Result<(), UseDisposition> {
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
    pub fn start_drink(&mut self, now_ms: u64) -> Result<(), UseDisposition> {
        if self.in_flight_since_ms.is_some() {
            return Err(UseDisposition::Exhausted);
        }
        self.in_flight_since_ms = Some(now_ms);
        Ok(())
    }

    pub fn settle_consumable(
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
    pub fn settle(&mut self, command_id: u64, disposition: UseDisposition, ambiguous: &[[u8; 16]]) {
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
pub struct ItemUseGates(pub Vec<(ExactActorRef, GameSessionId, ItemUseGate)>);

/// A parked lamp can finish during a checkpoint, before its original USE is retried.
/// Keep that terminal refusal in the existing use memo; current authority must not turn
/// the same previously refused command into a newly prepared lamp placement.
pub fn remember_hireling_result(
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

pub fn hireling_refusal(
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

#[derive(Clone, Copy)]
pub enum CooldownClass {
    Food,
    Potion,
    Other,
}

impl ItemUseGates {
    pub fn essence_pending(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0
            .iter()
            .any(|(a, s, gate)| *a == actor && *s == session && gate.essence_pending.is_some())
    }

    pub fn reserved_sources(&self, actor: ExactActorRef, session: GameSessionId) -> &[[u8; 16]] {
        self.0
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
            .map_or(&[], |(_, _, gate)| gate.unspendable.as_slice())
    }

    pub fn cooldown_remaining(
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn start_test_potion(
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
    pub fn stamina_extension_pending(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0
            .iter()
            .any(|(a, s, gate)| *a == actor && *s == session && gate.stamina_pending.is_some())
    }

    /// A use that memory answered and that spends nothing: a repeat of it is answered the same.
    pub fn used(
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

    pub fn settle_recovered_promotion_scroll(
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

    pub fn house_transfer_ready(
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
    pub fn move_house(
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
    pub fn gate(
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

#[derive(Debug, Clone)]
pub struct RetainedStaminaExtension {
    pub request: ItemUseRequest,
    pub wire: Vec<u8>,
}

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

/// The content record of exactly `definition`, as `generation_item_facts` resolves it.
pub fn record<'n>(
    native: &'n NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<&'n ItemProfileRecord> {
    native
        .item_policy(&definition.production_key, &definition.revision_ref)
        .map(|policy| policy.record())
        .filter(|record| production_ref(record) == *definition)
}

pub fn production_ref(record: &ItemProfileRecord) -> TypedDefinitionRef {
    let production = &record.production_definition;
    TypedDefinitionRef {
        family: production.family.clone(),
        production_key: production.production_key.clone(),
        revision_ref: production.revision_ref.clone(),
    }
}

/// Whether a character of `vocation` can ever use this item. A level it has yet to reach does not
/// count, and an item without a stated vocation is for everyone.
pub fn usable_by_vocation(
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

pub const fn base_vocation(vocation: Vocation) -> ReferenceBaseVocation {
    match vocation {
        Vocation::None => ReferenceBaseVocation::None,
        Vocation::Druid | Vocation::ElderDruid => ReferenceBaseVocation::Druid,
        Vocation::Sorcerer | Vocation::MasterSorcerer => ReferenceBaseVocation::Sorcerer,
        Vocation::Knight | Vocation::EliteKnight => ReferenceBaseVocation::Knight,
        Vocation::Paladin | Vocation::RoyalPaladin => ReferenceBaseVocation::Paladin,
        Vocation::Monk | Vocation::ExaltedMonk => ReferenceBaseVocation::Monk,
    }
}
