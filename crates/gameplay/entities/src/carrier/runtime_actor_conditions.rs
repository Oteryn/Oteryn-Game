//! COND-1c: one condition store in each occupied actor slot, under the existing owner fence.
//! A retry retains its prepared plan; it never replans an old occurrence at a new revision.

use super::*;
#[path = "runtime_actor_conditions/house_observation.rs"]
mod house_observation;
use oteryn_simulation_determinism::{DecisionOccurrenceId, SemanticTimeMicros};
pub use {
    oteryn_gameplay_domain::domain::condition::{
        ConditionRefusal, ConditionType, ConditionValues, DotElement, ExactSpeedRatio,
        RationalSpeedRange, SpeedRange, StatusKind,
        attributes::{AttributeModifier, AttributeModifiers, CombatSkill},
    },
    oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionStore, ConditionTick,
        DamageSchedule, DamageSegment, TickFacts, TickKind,
    },
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ActorConditionFacts {
    pub(super) hirintror_heal: i64,
    pub(super) white_pale_heal: i64,
    marker: &'static str,
    marker_id: u32,
    marker_ms: u32,
    marker_mana_interval_ms: u32,
    oppressor_ms: u32,
    damage_dealt_percent: u8,
    healing_received_percent: u8,
    paralysis: &'static str,
    paralysis_ms: u32,
    speed_a: i32,
    speed_b: i32,
}

// Invalid embedded data must never produce partial rules.
#[allow(clippy::expect_used)]
pub(super) static ACTOR_CONDITIONS: std::sync::LazyLock<ActorConditionFacts> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/combat/actor-conditions.json"
        ))
        .expect("invalid combat/actor-conditions")
    });

#[test]
fn actor_conditions_loads() {
    assert!(
        ACTOR_CONDITIONS
            .marker
            .ends_with(&ACTOR_CONDITIONS.marker_id.to_string())
    );
    assert!(
        ACTOR_CONDITIONS.oppressor_ms > 0
            && ACTOR_CONDITIONS.paralysis_ms > 0
            && ACTOR_CONDITIONS.speed_a < 0
    );
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ActorConditionState {
    store: ConditionStore<ExactActorRef>,
    revision: u64,
    at: u64,
    receipt: Option<ConditionReceipt>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerRuntimeState {
    pub(super) discovery_speed: u16,
    pub(super) rotten_presentation: super::rotten_blood_presentation::RottenBloodPresentation,
    pub(super) tile_entry_order: u64,
    pub(super) control_loss: Option<ControlLossMark>,
    pub(super) control_revision: u64,
    pub(super) staff_ghost: bool,
    pub(super) staff_invisible: bool,
    pub(super) staff_visibility_revision: u64,
    pub(super) conditions: ActorConditionState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatureCommitState {
    pub(super) operator_spawn_id: Option<[u8; 16]>,
    pub(super) tile_entry_order: u64,
    damage: DamageReceipts,
    pub(super) conditions: ActorConditionState,
    pub(super) field_entry_revision: Option<u64>,
    pub(super) field_entry: Option<super::runtime_actor_periodic::CreatureFieldEntry>,
}
impl std::ops::Deref for CreatureCommitState {
    type Target = DamageReceipts;
    fn deref(&self) -> &Self::Target {
        &self.damage
    }
}
impl std::ops::DerefMut for CreatureCommitState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.damage
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConditionSource {
    pub actor: ExactActorRef,
    pub session: Option<GameSessionId>,
    pub kind: ConditionSourceKind,
}

pub enum ActorConditionTransition<'a> {
    Apply {
        definition: &'a ConditionDefinition,
        source: ConditionSource,
        immunities: &'a [ConditionType],
        facts: ApplicationFacts<'a>,
    },
    /// One source-bound compound effect, at most the canonical per-actor limit.
    ApplyBatch {
        definitions: &'a [ConditionDefinition],
        source: ConditionSource,
        immunities: &'a [ConditionType],
        facts: ApplicationFacts<'a>,
    },
    /// Exact type, not its shared conflict key (curing paralysis must retain haste).
    RemoveType {
        kind: ConditionType,
        source: ConditionSource,
        facts: ApplicationFacts<'a>,
    },
    Cleanse(ApplicationFacts<'a>),
    /// One index from the composed owner's single Cleanse draw. `None` records the
    /// same occurrence atomically with a selection in the player's other owned store.
    CleanseSelected {
        facts: ApplicationFacts<'a>,
        index: Option<usize>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ConditionReceipt {
    occurrence: DecisionOccurrenceId,
    revision: u64,
    at: u64,
    source: Option<ConditionSource>,
}

/// Immutable value plan, never current actor/session authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorConditionPlan {
    actor: ExactActorRef,
    session: Option<GameSessionId>,
    receipt: ConditionReceipt,
    next: ConditionStore<ExactActorRef>,
    applications: Vec<Result<u32, ConditionRefusal>>,
}
impl ActorConditionPlan {
    /// Retained source-order outcomes; policy refusals are explicit no-effects.
    pub fn applications(&self) -> &[Result<u32, ConditionRefusal>] {
        &self.applications
    }
}

/// Frozen projection only. The owning HP consumer must preflight its whole pass and publish
/// this slot plan with HP/death in one owner-held transaction, never commit it before HP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorConditionTickPlan {
    condition: ActorConditionPlan,
    ticks: Vec<ConditionTick<ExactActorRef>>,
}
impl ActorConditionTickPlan {
    pub fn condition_plan(&self) -> &ActorConditionPlan {
        &self.condition
    }
    pub fn ticks(&self) -> &[ConditionTick<ExactActorRef>] {
        &self.ticks
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionOwnerError {
    Actor(CarrierError),
    FactsMismatch,
    TimeMismatch,
    StalePlan,
    RevisionExhausted,
    BatchSize,
    Condition(ConditionRefusal),
}

impl ActorConditionState {
    /// Called on the staged canonical Creature slot at its sole health-drain
    /// boundary. Advancing the condition revision prevents a pre-hit plan from
    /// restoring the removed invisibility after the HP commit.
    pub(super) fn remove_invisibility_on_drain(&mut self) -> Result<(), CarrierError> {
        let hidden = |kind| {
            matches!(
                kind,
                ConditionType::Invisible | ConditionType::Status(StatusKind::Invisible)
            )
        };
        if !self
            .store
            .instances()
            .iter()
            .any(|instance| hidden(instance.definition().condition_type()))
        {
            return Ok(());
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(CarrierError::CapacityArithmeticOverflow)?;
        self.store.remove_type(ConditionType::Invisible);
        self.store
            .remove_type(ConditionType::Status(StatusKind::Invisible));
        self.revision = revision;
        self.receipt = None;
        Ok(())
    }

    pub(super) fn has_type(&self, kind: ConditionType) -> bool {
        self.store
            .instances()
            .iter()
            .any(|instance| instance.definition().condition_type() == kind)
    }

    pub(super) fn remove_type_at(
        &mut self,
        kind: ConditionType,
        now: u64,
    ) -> Result<(), CarrierError> {
        if now < self.at || !self.store.accepts_time(now) {
            return Err(CarrierError::StaleAttackerSequence);
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(CarrierError::PlanConflict)?;
        self.store.remove_type(kind);
        self.revision = revision;
        self.at = now;
        self.receipt = None;
        Ok(())
    }
    pub(super) fn die(&mut self) {
        self.store.clear_on_death();
        self.receipt = None;
        // A dead actor cannot reacquire mutation authority; a fresh slot gets fresh state.
        self.revision = self.revision.saturating_add(1);
    }
}

pub(super) struct SoulpitConditionApplication<'a> {
    pub source: ExactActorRef,
    pub target: ExactActorRef,
    pub session: GameSessionId,
    pub definitions: &'a [ConditionDefinition],
    pub root: &'a oteryn_simulation_determinism::GameplayDecisionRoot,
    pub occurrence: DecisionOccurrenceId,
    pub now: u64,
    pub external_damage_delta: i32,
}

pub(super) struct SoulpitConditionMutation {
    index: usize,
    successor: ActorConditionState,
}

impl ChannelActorCarrier {
    /// The shared Instance runtime reads the same canonical store as Channel spell owners.
    /// This API accepts current continuity; it does not infer or create activity authority.
    pub fn scoped_actor_conditions(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
    ) -> Result<&ConditionStore<ExactActorRef>, CarrierError> {
        let index = self.validate_ref(continuity, actor.0)?;
        if !matches!(&self.slots[index], Slot::Occupied { generation, .. } | Slot::CreatureOccupied { generation, .. }
            if *generation == actor.0.actor_local_generation.0)
        {
            return Err(CarrierError::StaleActorGeneration);
        }
        match (&self.slots[index], session) {
            (
                Slot::Occupied {
                    lifecycle,
                    game_session_id: Some(current),
                    committed: true,
                    ..
                },
                Some(session),
            ) if *current == session => Ok(&lifecycle.conditions.store),
            (Slot::CreatureOccupied { committed, .. }, None) => Ok(&committed.conditions.store),
            _ => Err(CarrierError::PlayerReservationMismatch),
        }
    }

    pub(super) fn prepare_soulpit_conditions(
        &self,
        continuity: &NamespaceContinuityGuard,
        application: SoulpitConditionApplication<'_>,
    ) -> Result<SoulpitConditionMutation, CarrierError> {
        self.require_soulpit_instance(continuity)?;
        let SoulpitConditionApplication {
            source,
            target,
            session,
            definitions,
            root,
            occurrence,
            now,
            external_damage_delta,
        } = application;
        let source_index = self.validate_summon_actor(continuity, source)?;
        if !matches!(&self.slots[source_index], Slot::CreatureOccupied { health: 1.., spell_combat, .. }
            if spell_combat.soulpit.and_then(|tag| tag.boss).is_some_and(|boss| boss.ability == oteryn_gameplay_domain::domain::soulpit::BossAbility::Oppressor))
        {
            return Err(CarrierError::InvalidCreatureTarget);
        }
        let index = self.player_slot_index(continuity, target.0, session)?;
        self.assert_slot_spell_unreserved(index)?;
        let Slot::Occupied {
            lifecycle,
            spell_combat,
            ..
        } = &self.slots[index]
        else {
            return Err(CarrierError::PlayerReservationMismatch);
        };
        if lifecycle.control_loss.is_some() || now < lifecycle.conditions.at {
            return Err(CarrierError::PlanConflict);
        }
        let source = ConditionSource {
            actor: source,
            session: None,
            kind: ConditionSourceKind::Creature,
        };
        let mut successor = lifecycle.conditions.clone();
        successor.store.expire_non_ticking(now);
        for definition in definitions {
            let facts = &*ACTOR_CONDITIONS;
            let valid = match definition.values() {
                ConditionValues::TimedStatus {
                    kind: StatusKind::Rooted | StatusKind::Feared,
                    duration_ms,
                }
                | ConditionValues::Gate {
                    gate: oteryn_gameplay_domain::domain::condition::ConditionGate::Powerless,
                    duration_ms,
                } => duration_ms == facts.oppressor_ms,
                ConditionValues::IntenseHex {
                    duration_ms,
                    damage_dealt_percent,
                    healing_received_percent,
                } => {
                    duration_ms == facts.oppressor_ms
                        && damage_dealt_percent == facts.damage_dealt_percent
                        && healing_received_percent == facts.healing_received_percent
                }
                _ => false,
            };
            if !valid {
                return Err(CarrierError::InvalidCommitBinding);
            }
            match successor.store.apply_with_external_damage_buff(
                definition,
                Some(source.actor),
                source.kind,
                &[],
                &ApplicationFacts {
                    now,
                    base_speed: 0,
                    mana_shield_capacity: 0,
                    target_reentry_protected: spell_combat
                        .reentry
                        .is_some_and(|(_, until)| now < until),
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: root,
                    occurrence,
                },
                external_damage_delta,
            ) {
                Ok(_)
                | Err(
                    ConditionRefusal::Immune
                    | ConditionRefusal::ReentryProtected
                    | ConditionRefusal::KeptCurrent
                    | ConditionRefusal::InstanceLimit,
                ) => {}
                Err(_) => return Err(CarrierError::InvalidCommitBinding),
            }
        }
        successor.revision = successor
            .revision
            .checked_add(1)
            .ok_or(CarrierError::CapacityArithmeticOverflow)?;
        successor.at = now;
        successor.receipt = Some(ConditionReceipt {
            occurrence,
            revision: lifecycle.conditions.revision,
            at: now,
            source: Some(source),
        });
        Ok(SoulpitConditionMutation { index, successor })
    }

    pub(super) fn publish_soulpit_conditions(&mut self, changes: Vec<SoulpitConditionMutation>) {
        for change in changes {
            if let Slot::Occupied { lifecycle, .. } = &mut self.slots[change.index] {
                lifecycle.conditions = change.successor;
            }
        }
    }
}

/// The live condition preimage is distinct from any primary spell successor.
#[derive(Debug, Clone)]
pub(super) struct SpellParalysisPreimage {
    conditions: ActorConditionState,
    target: super::runtime_actor_companion::CompanionSnapshot,
}

impl ChannelRuntimeV1 {
    /// Resolve only the canonical charm leaf through the existing condition owner.
    /// All writes are to the spell's data clone, including policy no-effect receipts.
    #[allow(
        clippy::too_many_arguments,
        reason = "the retained leaf keeps its source, target, occurrence and exact preimage explicit"
    )]
    pub(super) fn stage_spell_charm_paralysis(
        &self,
        next: &mut ChannelActorCarrier,
        batch: &super::runtime_actor_spell_types::OwnerCombatBatch,
        target: ExactActorRef,
        root: &oteryn_simulation_determinism::GameplayDecisionRoot,
        occurrence: DecisionOccurrenceId,
        expected: Option<&SpellParalysisPreimage>,
    ) -> Result<SpellParalysisPreimage, ConditionOwnerError> {
        let index = self.condition_index(target, None)?;
        let snapshot = self
            .companion_snapshot(target)
            .map_err(ConditionOwnerError::Actor)?;
        let current = self.condition_state(index);
        if expected.is_some_and(|before| before.conditions != *current || before.target != snapshot)
        {
            return Err(ConditionOwnerError::StalePlan);
        }
        if snapshot.health <= 0
            || snapshot.state.master.is_some()
            || snapshot.state.policy.is_familiar
        {
            return Err(ConditionOwnerError::FactsMismatch);
        }
        let now = batch.now_us.ok_or(ConditionOwnerError::TimeMismatch)?;
        let definition = ConditionDefinition::new(
            ACTOR_CONDITIONS.paralysis,
            1,
            ConditionValues::Speed {
                paralysis: true,
                range: SpeedRange {
                    a_min: ACTOR_CONDITIONS.speed_a,
                    a_max: ACTOR_CONDITIONS.speed_a,
                    b_min: ACTOR_CONDITIONS.speed_b,
                    b_max: ACTOR_CONDITIONS.speed_b,
                },
                duration_ms: ACTOR_CONDITIONS.paralysis_ms,
            },
        )
        .ok_or(ConditionOwnerError::FactsMismatch)?;
        let definitions = [definition];
        let base_speed = u16::try_from(snapshot.state.policy.base_speed)
            .map_err(|_| ConditionOwnerError::FactsMismatch)?;
        let transition = || ActorConditionTransition::ApplyBatch {
            definitions: &definitions,
            source: ConditionSource {
                actor: batch.caster,
                session: Some(batch.command.game_session_id()),
                kind: ConditionSourceKind::Player,
            },
            immunities: &snapshot.state.policy.condition_immunities,
            facts: ApplicationFacts {
                now: now.get(),
                base_speed,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: false,
                decision_root: root,
                occurrence,
            },
        };
        // Validate the exact live preimage even if an earlier staged major killed the target.
        self.prepare_actor_condition(target, None, transition(), now)?;
        let Slot::CreatureOccupied {
            health, committed, ..
        } = &mut next.slots[index]
        else {
            return Err(ConditionOwnerError::FactsMismatch);
        };
        if *health > 0 {
            let plan = self.prepare_actor_condition_from_state(
                target,
                None,
                transition(),
                now,
                &committed.conditions,
            )?;
            committed.conditions = ActorConditionState {
                store: plan.next,
                revision: committed
                    .conditions
                    .revision
                    .checked_add(1)
                    .ok_or(ConditionOwnerError::RevisionExhausted)?,
                at: now.get(),
                receipt: Some(plan.receipt),
            };
        }
        Ok(SpellParalysisPreimage {
            conditions: current.clone(),
            target: snapshot,
        })
    }

    fn condition_index(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
    ) -> Result<usize, ConditionOwnerError> {
        self.carrier
            .lookup(&self.continuity, actor.0)
            .map_err(ConditionOwnerError::Actor)?;
        match session {
            Some(session) => self
                .carrier
                .player_slot_index(&self.continuity, actor.0, session)
                .map_err(ConditionOwnerError::Actor),
            None => {
                let index = self
                    .carrier
                    .validate_ref(&self.continuity, actor.0)
                    .map_err(ConditionOwnerError::Actor)?;
                if matches!(self.carrier.slots[index], Slot::CreatureOccupied { .. }) {
                    Ok(index)
                } else {
                    Err(ConditionOwnerError::Actor(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlayerReservationMismatch,
                    ))
                }
            }
        }
    }

    fn condition_state(&self, index: usize) -> &ActorConditionState {
        match &self.carrier.slots[index] {
            Slot::Occupied { lifecycle, .. } => &lifecycle.conditions,
            Slot::CreatureOccupied { committed, .. } => &committed.conditions,
            _ => unreachable!("validated occupied actor"),
        }
    }

    fn condition_source(
        &self,
        source: ConditionSource,
        target: ExactActorRef,
    ) -> Result<(), ConditionOwnerError> {
        self.condition_index(source.actor, source.session)?;
        let valid = match source.kind {
            ConditionSourceKind::Player => source.session.is_some(),
            ConditionSourceKind::Creature => source.session.is_none(),
            ConditionSourceKind::SelfUse => source.actor == target,
            // Spatial field provenance needs its owning continuation; this actor-source API
            // cannot manufacture it from a caller-selected actor.
            ConditionSourceKind::Field | ConditionSourceKind::Restored => false,
        };
        if valid {
            Ok(())
        } else {
            Err(ConditionOwnerError::FactsMismatch)
        }
    }

    pub fn actor_conditions(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
    ) -> Result<&ConditionStore<ExactActorRef>, ConditionOwnerError> {
        let index = self.condition_index(actor, session)?;
        Ok(&self.condition_state(index).store)
    }

    /// Current source-store read for merged Creature buffs; stale owner time
    /// cannot turn a newer buff into a guessed expired/absent modifier.
    pub fn actor_conditions_at(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        now: u64,
    ) -> Result<&ConditionStore<ExactActorRef>, ConditionOwnerError> {
        let index = self.condition_index(actor, session)?;
        let current = self.condition_state(index);
        if now < current.at || !current.store.accepts_time(now) {
            return Err(ConditionOwnerError::TimeMismatch);
        }
        Ok(&current.store)
    }

    /// The LIGHT condition of a House resident, read under its House owner.
    pub fn house_actor_light_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> Option<(u8, Option<u8>)> {
        self.house_player_control_facts(actor, session).ok()?;
        let index = usize::try_from(actor.actor_local_id())
            .ok()?
            .checked_sub(1)?;
        let current = self.condition_state(index);
        (now >= current.at && current.store.accepts_time(now))
            .then(|| current.store.light_at(now))
            .flatten()
    }
    /// Read the current actor's active contribution, never an expired stored speed.
    pub fn actor_active_speed_delta(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        now: SemanticTimeMicros,
    ) -> Result<i64, ConditionOwnerError> {
        let index = self.condition_index(actor, session)?;
        let current = self.condition_state(index);
        if now.get() < current.at {
            return Err(ConditionOwnerError::TimeMismatch);
        }
        if let Slot::CreatureOccupied {
            companion: Some(companion),
            ..
        } = &self.carrier.slots[index]
        {
            if !companion.conditions.accepts_time(now.get())
                || !current.store.accepts_time(now.get())
            {
                return Err(ConditionOwnerError::TimeMismatch);
            }
            use oteryn_gameplay_domain::domain::condition::ConflictKey;
            let native = current.store.active_at(ConflictKey::Speed, now.get());
            let companion_speed = companion
                .conditions
                .active_at(ConflictKey::Speed, now.get());
            let delta = match (native, companion_speed) {
                (Some(a), Some(b))
                    if a.definition() == b.definition()
                        && a.provenance() == b.provenance()
                        && current.store.active_speed_delta(now.get())
                            == companion.conditions.active_speed_delta(now.get()) =>
                {
                    current.store.active_speed_delta(now.get())
                }
                // One creature has one speed condition: the later one replaced the other
                // (creature.cpp `onAddCondition`), whichever store took it.
                (Some(a), Some(b)) if b.started_at() > a.started_at() => {
                    companion.conditions.active_speed_delta(now.get())
                }
                (Some(_), Some(_)) => current.store.active_speed_delta(now.get()),
                (Some(_), None) => current.store.active_speed_delta(now.get()),
                (None, _) => companion.conditions.active_speed_delta(now.get()),
            };
            return Ok(delta.saturating_add(i64::from(companion.creation_speed_delta)));
        }
        let discovery = match &self.carrier.slots[index] {
            Slot::Occupied { lifecycle, .. } => lifecycle.discovery_speed,
            _ => 0,
        };
        Ok(current
            .store
            .active_speed_delta(now.get())
            .saturating_add(i64::from(discovery)))
    }

    /// Replace the single discovery contribution, independently of timed haste/paralysis.
    pub fn set_player_discovery_speed(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        bonus: u16,
    ) -> Result<(), ConditionOwnerError> {
        let index = self.condition_index(actor, Some(session))?;
        self.assert_actor_spell_unreserved(actor)
            .map_err(ConditionOwnerError::Actor)?;
        let Slot::Occupied { lifecycle, .. } = &mut self.carrier.slots[index] else {
            return Err(ConditionOwnerError::FactsMismatch);
        };
        if lifecycle.control_loss.is_some() {
            return Err(ConditionOwnerError::FactsMismatch);
        }
        lifecycle.discovery_speed = bonus;
        Ok(())
    }

    /// Prepare only non-ticking expiry under the same actor revision as other transitions.
    /// The owner retains this original plan for replay; no timer or tick consumer is added.
    pub fn prepare_actor_condition_expiry(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        occurrence: DecisionOccurrenceId,
        now: SemanticTimeMicros,
    ) -> Result<ActorConditionPlan, ConditionOwnerError> {
        let index = self.condition_index(actor, session)?;
        let current = self.condition_state(index);
        if now.get() < current.at {
            return Err(ConditionOwnerError::TimeMismatch);
        }
        if current
            .receipt
            .is_some_and(|receipt| receipt.occurrence == occurrence)
        {
            return Err(ConditionOwnerError::StalePlan);
        }
        let mut next = current.store.clone();
        next.expire_non_ticking(now.get());
        Ok(ActorConditionPlan {
            actor,
            session,
            next,
            applications: Vec::new(),
            receipt: ConditionReceipt {
                occurrence,
                revision: current.revision,
                at: now.get(),
                source: None,
            },
        })
    }

    /// Project the canonical slot's due work; retained provenance remains valid after a
    /// caster dies. Target generation/session/clock/revision are independently current.
    /// Preparing or abandoning the projection never consumes ticks in the live store.
    pub fn prepare_actor_condition_ticks(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        occurrence: DecisionOccurrenceId,
        facts: TickFacts,
        now: SemanticTimeMicros,
    ) -> Result<ActorConditionTickPlan, ConditionOwnerError> {
        let index = self.condition_index(actor, session)?;
        let current = self.condition_state(index);
        if now.get() < current.at {
            return Err(ConditionOwnerError::TimeMismatch);
        }
        if current
            .receipt
            .is_some_and(|receipt| receipt.occurrence == occurrence)
        {
            return Err(ConditionOwnerError::StalePlan);
        }
        let mut next = current.store.clone();
        let ticks = next.take_due(now.get(), facts);
        Ok(ActorConditionTickPlan {
            ticks,
            condition: ActorConditionPlan {
                actor,
                session,
                next,
                applications: Vec::new(),
                receipt: ConditionReceipt {
                    occurrence,
                    revision: current.revision,
                    at: now.get(),
                    source: None,
                },
            },
        })
    }

    /// Read/resolve one transition while holding the Channel owner. No slot changes yet.
    pub fn prepare_actor_condition(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        transition: ActorConditionTransition<'_>,
        now: SemanticTimeMicros,
    ) -> Result<ActorConditionPlan, ConditionOwnerError> {
        let index = self.condition_index(actor, session)?;
        self.prepare_actor_condition_from_state(
            actor,
            session,
            transition,
            now,
            self.condition_state(index),
        )
    }

    fn prepare_actor_condition_from_state(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        transition: ActorConditionTransition<'_>,
        now: SemanticTimeMicros,
        current: &ActorConditionState,
    ) -> Result<ActorConditionPlan, ConditionOwnerError> {
        let (facts, source) = match &transition {
            ActorConditionTransition::Apply { facts, source, .. }
            | ActorConditionTransition::ApplyBatch { facts, source, .. }
            | ActorConditionTransition::RemoveType { facts, source, .. } => (*facts, Some(*source)),
            ActorConditionTransition::Cleanse(facts)
            | ActorConditionTransition::CleanseSelected { facts, .. } => (*facts, None),
        };
        if facts.target_is_player != session.is_some() || (source.is_none() && session.is_none()) {
            return Err(ConditionOwnerError::FactsMismatch);
        }
        if facts.now != now.get() || now.get() < current.at {
            return Err(ConditionOwnerError::TimeMismatch);
        }
        if current
            .receipt
            .is_some_and(|receipt| receipt.occurrence == facts.occurrence)
        {
            return Err(ConditionOwnerError::StalePlan);
        }
        if let Some(source) = source {
            self.condition_source(source, actor)?;
        }
        let mut next = current.store.clone();
        next.expire_non_ticking(now.get());
        let mut applications = Vec::new();
        match transition {
            ActorConditionTransition::Apply {
                definition,
                source,
                immunities,
                ..
            } => {
                next.apply(
                    definition,
                    Some(source.actor),
                    source.kind,
                    immunities,
                    &facts,
                )
                .map_err(ConditionOwnerError::Condition)?;
            }
            ActorConditionTransition::ApplyBatch {
                definitions,
                source,
                immunities,
                ..
            } => {
                if definitions.is_empty() || definitions.len() > 16 {
                    return Err(ConditionOwnerError::BatchSize);
                }
                for definition in definitions {
                    let result = next
                        .apply(
                            definition,
                            Some(source.actor),
                            source.kind,
                            immunities,
                            &facts,
                        )
                        .map(|applied| applied.sequence);
                    match result {
                        Ok(_)
                        | Err(
                            ConditionRefusal::Immune
                            | ConditionRefusal::ReentryProtected
                            | ConditionRefusal::KeptCurrent
                            | ConditionRefusal::ZeroDamage,
                        ) => applications.push(result),
                        Err(error) => return Err(ConditionOwnerError::Condition(error)),
                    }
                }
            }
            ActorConditionTransition::RemoveType { kind, .. } => {
                next.remove_type(kind);
            }
            ActorConditionTransition::Cleanse(_) => {
                if let Some(plan) = next
                    .prepare_cleanse(&facts)
                    .map_err(ConditionOwnerError::Condition)?
                {
                    next.commit_cleanse(plan);
                }
            }
            ActorConditionTransition::CleanseSelected { index, .. } => {
                if let Some(index) = index {
                    let plan = next
                        .prepare_cleanse_at_index(&facts, index)
                        .map_err(ConditionOwnerError::Condition)?
                        .ok_or(ConditionOwnerError::FactsMismatch)?;
                    next.commit_cleanse(plan);
                }
            }
        }
        Ok(ActorConditionPlan {
            actor,
            session,
            next,
            applications,
            receipt: ConditionReceipt {
                occurrence: facts.occurrence,
                revision: current.revision,
                at: now.get(),
                source,
            },
        })
    }

    /// The immutable callback cannot alter slot authority. All validation and allocation
    /// precede it; a refusal never consumes the canonical condition projection.
    pub fn commit_actor_condition_with_vitals<R>(
        &mut self,
        plan: &ActorConditionPlan,
        now: SemanticTimeMicros,
        commit: impl FnOnce(&Self) -> Option<R>,
    ) -> Result<Option<R>, ConditionOwnerError> {
        self.commit_actor_condition_with_life_result(plan, now, |runtime| {
            commit(runtime).map(|receipt| (receipt, false))
        })
    }

    pub fn commit_actor_condition_with_life_result<R>(
        &mut self,
        plan: &ActorConditionPlan,
        now: SemanticTimeMicros,
        commit_vitals: impl FnOnce(&Self) -> Option<(R, bool)>,
    ) -> Result<Option<R>, ConditionOwnerError> {
        let index = self.condition_index(plan.actor, plan.session)?;
        // SPELL-LOCK-2 §1.3: as in `commit_actor_condition`.
        self.assert_actor_spell_unreserved(plan.actor)
            .map_err(ConditionOwnerError::Actor)?;
        let current = self.condition_state(index);
        if plan.receipt.at > now.get() || now.get() < current.at {
            return Err(ConditionOwnerError::TimeMismatch);
        }
        if current.receipt == Some(plan.receipt) && current.store == plan.next {
            return Ok(None);
        }
        if current.revision != plan.receipt.revision || plan.receipt.at != now.get() {
            return Err(ConditionOwnerError::StalePlan);
        }
        if let Some(source) = plan.receipt.source {
            self.condition_source(source, plan.actor)?;
        }
        let revision = current
            .revision
            .checked_add(1)
            .ok_or(ConditionOwnerError::RevisionExhausted)?;
        let mut next = ActorConditionState {
            store: plan.next.clone(),
            revision,
            at: now.get(),
            receipt: Some(plan.receipt),
        };
        let Some((receipt, lethal)) = commit_vitals(self) else {
            return Ok(None);
        };
        if lethal {
            next.store.clear_on_death();
            next.receipt = None;
        }
        // The callback had only &Self. The exact validated occupied slot cannot retire
        // or change generation between preflight and this allocation-free publication.
        match &mut self.carrier.slots[index] {
            Slot::Occupied { lifecycle, .. } => lifecycle.conditions = next,
            Slot::CreatureOccupied { committed, .. } => committed.conditions = next,
            _ => unreachable!("immutable callback preserves validated occupied slot"),
        }
        Ok(Some(receipt))
    }

    /// Couple native player vitals to its canonical condition slot. The callback has no
    /// mutable runtime authority. Checked revision is prepared before any HP/mint write.
    pub fn commit_player_vitals_with_death_clear<R>(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        commit: impl FnOnce(&Self) -> Option<(R, bool)>,
    ) -> Result<Option<R>, ConditionOwnerError> {
        let index = self.condition_index(actor, Some(session))?;
        // SPELL-LOCK-2 §1.3: as in `commit_actor_condition`.
        self.assert_actor_spell_unreserved(actor)
            .map_err(ConditionOwnerError::Actor)?;
        let revision = self
            .condition_state(index)
            .revision
            .checked_add(1)
            .ok_or(ConditionOwnerError::RevisionExhausted)?;
        let Some((receipt, lethal)) = commit(self) else {
            return Ok(None);
        };
        if lethal {
            let Slot::Occupied { lifecycle, .. } = &mut self.carrier.slots[index] else {
                unreachable!("immutable callback preserves validated player")
            };
            lifecycle.conditions.store.clear_on_death();
            lifecycle.conditions.revision = revision;
            lifecycle.conditions.receipt = None;
        }
        Ok(Some(receipt))
    }

    /// Existing respawn owner calls this after its successful position preflight/commit.
    /// Exact native player slot/session is the only scope. This cannot affect other actors.
    pub(super) fn clear_respawn_player_conditions(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        let Ok(index) = self.condition_index(actor, Some(session)) else {
            return;
        };
        if let Slot::Occupied { lifecycle, .. } = &mut self.carrier.slots[index] {
            lifecycle.conditions.die();
        }
    }

    /// Revalidate independently current scope, slot generation and session at the sole write.
    /// Exactly one receipt is retained; old prepared revisions can never apply again.
    pub fn commit_actor_condition(
        &mut self,
        plan: &ActorConditionPlan,
        now: SemanticTimeMicros,
    ) -> Result<bool, ConditionOwnerError> {
        let index = self.condition_index(plan.actor, plan.session)?;
        // SPELL-LOCK-2 §1.3: a slot reserved by a pending spell batch changes only through that
        // batch's install or release; this commit refuses retryably until then.
        self.assert_actor_spell_unreserved(plan.actor)
            .map_err(ConditionOwnerError::Actor)?;
        let current = self.condition_state(index);
        if plan.receipt.at > now.get() || now.get() < current.at {
            return Err(ConditionOwnerError::TimeMismatch);
        }
        if current.receipt == Some(plan.receipt) && current.store == plan.next {
            return Ok(false);
        }
        if current.revision != plan.receipt.revision || plan.receipt.at != now.get() {
            return Err(ConditionOwnerError::StalePlan);
        }
        if let Some(source) = plan.receipt.source {
            self.condition_source(source, plan.actor)?;
        }
        let revision = current
            .revision
            .checked_add(1)
            .ok_or(ConditionOwnerError::RevisionExhausted)?;
        let state = match &mut self.carrier.slots[index] {
            Slot::Occupied { lifecycle, .. } => &mut lifecycle.conditions,
            Slot::CreatureOccupied { committed, .. } => &mut committed.conditions,
            _ => unreachable!("validated occupied actor"),
        };
        state.store = plan.next.clone();
        state.revision = revision;
        state.at = now.get();
        state.receipt = Some(plan.receipt);
        Ok(true)
    }
}

#[cfg(test)]
#[path = "runtime_actor_conditions_tests.rs"]
mod tests;

impl ChannelRuntimeV1 {
    // Removal is an existing accepted owner operation, not a fabricated applying caster.
    // Parent source consumers prove source registration, Combat and external fence first.
    fn stage_creature_paralysis_removal(
        &self,
        actor: ExactActorRef,
        now: u64,
    ) -> Result<(usize, ActorConditionState), CarrierError> {
        if !self.contains_live_creature(actor) {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
            );
        }
        let index = self.condition_index(actor, None).map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration
        })?;
        if let Slot::CreatureOccupied {
            companion: Some(companion),
            ..
        } = &self.carrier.slots[index]
            && !companion.conditions.accepts_time(now)
        {
            return Err(CarrierError::StaleAttackerSequence);
        }
        let mut next = self.condition_state(index).clone();
        next.remove_type_at(ConditionType::Paralysis, now)?;
        Ok((index, next))
    }

    fn publish_creature_condition_removal(&mut self, index: usize, next: ActorConditionState) {
        // Exact native positive-HP heal methods never retire or replace physical slots.
        if let Slot::CreatureOccupied {
            committed,
            companion,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        {
            committed.conditions = next;
            if let Some(companion) = companion {
                companion.conditions.remove_type(ConditionType::Paralysis);
            }
            spell_combat.paralysed = false;
        } else {
            unreachable!("native positive HP heal preserves preflighted slot")
        }
    }
    pub fn commit_source_creature_heal_and_cure(
        &mut self,
        content: [u8; 32],
        heal: &[(ExactActorRef, String, u64, u64)],
        cure: &[ExactActorRef],
        now: u64,
    ) -> Result<Vec<OwnerDamageResult>, CarrierError> {
        if content != self.content_pin().server_artifact_digest() {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionContextMismatch,
            );
        }
        if cure.len() > 64 {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::AllocationFailed,
            );
        }
        let mut prepared = Vec::new();
        prepared.try_reserve(cure.len()).map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::AllocationFailed
        })?;
        for (n, actor) in cure.iter().enumerate() {
            if cure[..n].contains(actor) {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
            // SPELL-LOCK-2 §1.3: a cure-only actor is outside the heal batch's own check, so
            // every distinct cure slot refuses retryably here, before any HP or condition write.
            self.assert_actor_spell_unreserved(*actor)?;
            prepared.push(self.stage_creature_paralysis_removal(*actor, now)?);
        }
        // Native all-target preflight includes physical generation, source-world and encounter
        // shared-HP fanout. A failure publishes neither HP nor any canonical condition slot.
        let receipts = self.commit_source_creature_heal_batch(content, heal)?;
        for (index, next) in prepared {
            self.publish_creature_condition_removal(index, next);
        }
        Ok(receipts)
    }
    pub fn commit_creature_self_heal_and_cure(
        &mut self,
        ledger: &mut CreatureSelfHealLedger,
        registration: &CreatureSelfHealRegistration,
        actor: ExactActorRef,
        sequence: u64,
        draw: i64,
        now: u64,
    ) -> Result<OwnerDamageResult, CarrierError> {
        let (index, next) = self.stage_creature_paralysis_removal(actor, now)?;
        let result = self.commit_creature_self_heal(ledger, registration, actor, sequence, draw)?;
        // Registration owns source highwater; A+B+retryA never reacquires a new cure.
        if result.applied {
            self.publish_creature_condition_removal(index, next)
        }
        Ok(result)
    }

    /// A condition that a creature casts on itself (Crystal monster.cpp:1352-1372): its speed, its
    /// invisibility or another look. The cast bypasses the caster's own immunity. Haste ends paralysis (creature.cpp `onAddCondition`), which may
    /// stand in either condition store of the creature. One think's occurrence applies once.
    pub fn commit_creature_self_condition(
        &mut self,
        actor: ExactActorRef,
        definition: &ConditionDefinition,
        facts: ApplicationFacts<'_>,
    ) -> Result<(), ConditionOwnerError> {
        let now = SemanticTimeMicros::from_micros(facts.now);
        let plan = self.prepare_actor_condition(
            actor,
            None,
            ActorConditionTransition::Apply {
                definition,
                source: ConditionSource {
                    actor,
                    session: None,
                    kind: ConditionSourceKind::SelfUse,
                },
                immunities: &[],
                facts,
            },
            now,
        )?;
        let index = self.condition_index(actor, None)?;
        self.commit_actor_condition(&plan, now)?;
        if definition.condition_type() == ConditionType::Haste
            && let Slot::CreatureOccupied {
                companion,
                spell_combat,
                ..
            } = &mut self.carrier.slots[index]
        {
            if let Some(companion) = companion {
                companion.conditions.remove_type(ConditionType::Paralysis);
            }
            spell_combat.paralysed = false;
        }
        Ok(())
    }
}

impl ChannelRuntimeV1 {
    /// Typed removal after source consumer admission, under existing owner revision/clock.
    /// It grants no applying actor or new immunity and never invokes a DoT tick.
    pub fn prepare_actor_condition_removal(
        &self,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        kind: ConditionType,
        occurrence: DecisionOccurrenceId,
        now: SemanticTimeMicros,
    ) -> Result<ActorConditionPlan, ConditionOwnerError> {
        let mut plan = self.prepare_actor_condition_expiry(actor, session, occurrence, now)?;
        plan.next.remove_type(kind);
        Ok(plan)
    }
}

impl ChannelRuntimeV1 {
    /// Existing canonical condition owner: preflight every distinct physical slot before
    /// the immutable Player owner callback. No authority/condition side collection.
    pub fn commit_actor_condition_batch_with_vitals<R>(
        &mut self,
        plans: &[ActorConditionPlan],
        now: SemanticTimeMicros,
        commit: impl FnOnce(&Self) -> Option<R>,
    ) -> Result<Option<R>, ConditionOwnerError> {
        if plans.len() > 64 {
            return Err(ConditionOwnerError::FactsMismatch);
        }
        let mut successors: Vec<(usize, ActorConditionState)> = Vec::new();
        successors
            .try_reserve(plans.len())
            .map_err(|_| ConditionOwnerError::FactsMismatch)?;
        for plan in plans {
            if plan.session.is_some() {
                return Err(ConditionOwnerError::FactsMismatch);
            }
            let index = self.condition_index(plan.actor, None)?;
            // SPELL-LOCK-2 §1.3: as in `commit_actor_condition`, before any slot is written.
            self.assert_actor_spell_unreserved(plan.actor)
                .map_err(ConditionOwnerError::Actor)?;
            if successors.iter().any(|(old, _)| *old == index) {
                return Err(ConditionOwnerError::FactsMismatch);
            }
            let current = self.condition_state(index);
            if now.get() < current.at || plan.receipt.at != now.get() {
                return Err(ConditionOwnerError::TimeMismatch);
            }
            if current.revision != plan.receipt.revision
                || current
                    .receipt
                    .is_some_and(|r| r.occurrence == plan.receipt.occurrence)
            {
                return Err(ConditionOwnerError::StalePlan);
            }
            if let Some(source) = plan.receipt.source {
                self.condition_source(source, plan.actor)?;
            }
            let revision = current
                .revision
                .checked_add(1)
                .ok_or(ConditionOwnerError::RevisionExhausted)?;
            successors.push((
                index,
                ActorConditionState {
                    store: plan.next.clone(),
                    revision,
                    at: now.get(),
                    receipt: Some(plan.receipt),
                },
            ));
        }
        let Some(receipt) = commit(self) else {
            return Ok(None);
        };
        for (index, next) in successors {
            let Slot::CreatureOccupied { committed, .. } = &mut self.carrier.slots[index] else {
                unreachable!("immutable callback preserves preflighted exact Creature slots");
            };
            committed.conditions = next;
        }
        Ok(Some(receipt))
    }
}

impl ChannelRuntimeV1 {
    /// NX-1 owner-only flag installation after current signed staff authorization.
    /// Retirement drops this occupied-slot state; no flag survives actor reuse.
    pub fn set_staff_visibility(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        ghost: bool,
        invisible: bool,
    ) -> Result<(), CarrierError> {
        self.player_control_facts(actor, session)?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let next_revision = match &self.carrier.slots[index] {
            Slot::Occupied { lifecycle, .. } => {
                if lifecycle.staff_ghost == ghost && lifecycle.staff_invisible == invisible {
                    return Ok(());
                }
                lifecycle
                    .staff_visibility_revision
                    .checked_add(1)
                    .ok_or(CarrierError::PositionRevisionExhausted)?
            }
            _ => return Err(CarrierError::StaleActorGeneration),
        };
        let expected = self.read_actor_position(actor)?;
        // A mode change is a visible actor update even when the actor does not walk.
        self.carrier.compare_commit_position(
            &self.continuity,
            expected.0,
            expected.0.version.context,
            expected.0.version.position,
        )?;
        let Slot::Occupied { lifecycle, .. } = &mut self.carrier.slots[index] else {
            unreachable!("exclusive exact staff-player slot remained occupied");
        };
        lifecycle.staff_ghost = ghost;
        lifecycle.staff_invisible = invisible;
        lifecycle.staff_visibility_revision = next_revision;
        Ok(())
    }
    /// Current owner facts, never a grant of staff permission to the caller.
    pub fn actor_staff_visibility(
        &self,
        actor: ExactActorRef,
    ) -> Result<(bool, bool, u64), CarrierError> {
        self.owner_fence()?;
        let index = self.carrier.current_slot_index(&self.continuity, actor.0)?;
        Ok(match &self.carrier.slots[index] {
            Slot::Occupied { lifecycle, .. } => (
                lifecycle.staff_ghost,
                lifecycle.staff_invisible,
                lifecycle.staff_visibility_revision,
            ),
            _ => (false, false, 0),
        })
    }
}

impl PlayerRuntimeState {
    pub(super) fn clear_control_loss(&mut self) -> Result<(), CarrierError> {
        if self.control_loss.is_some() {
            self.control_revision = self
                .control_revision
                .checked_add(1)
                .ok_or(CarrierError::ControlLossConflict)?;
            self.control_loss = None;
        }
        Ok(())
    }
}
impl ChannelRuntimeV1 {
    /// Monotonic current-slot control transition stamp; restore never recreates an old stamp.
    pub fn player_control_revision(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<u64, CarrierError> {
        self.player_control_facts(actor, session)?;
        let index = self
            .carrier
            .player_slot_index(&self.continuity, actor.0, session)?;
        match &self.carrier.slots[index] {
            Slot::Occupied { lifecycle, .. } => Ok(lifecycle.control_revision),
            _ => Err(CarrierError::ControlLossConflict),
        }
    }
}

// Prepared in the canonical ActorConditionState module. Caller publishes this
// successor only in the same staged slot as the canceled lethal hit receipt.
impl ActorConditionState {
    pub(super) fn prepare_w01_lethal_heal(
        &self,
        actor: ExactActorRef,
        content: [u8; 32],
        binding: &[u8],
        now_ms: u64,
    ) -> Result<Option<Self>, CarrierError> {
        use oteryn_gameplay_domain::domain::condition::ConflictKey;
        use oteryn_simulation_determinism::GameplayDecisionRoot;
        use sha2::{Digest, Sha256};
        let now = now_ms
            .checked_mul(1000)
            .ok_or(CarrierError::DamageOverflow)?;
        if now < self.at {
            return Err(CarrierError::PlanConflict);
        }
        if self
            .store
            // Source Lua observes the stored condition until postattack housekeeping.
            .get(ConflictKey::SpellRegeneration(ACTOR_CONDITIONS.marker_id))
            .is_some()
        {
            return Ok(None);
        }
        let definition = ConditionDefinition::new(
            ACTOR_CONDITIONS.marker,
            1,
            ConditionValues::SpellRegeneration {
                duration_ms: ACTOR_CONDITIONS.marker_ms,
                sub_id: ACTOR_CONDITIONS.marker_id,
                health_gain: 0,
                health_interval_ms: ACTOR_CONDITIONS.marker_ms,
                mana_gain: 0,
                mana_interval_ms: ACTOR_CONDITIONS.marker_mana_interval_ms,
            },
        )
        .ok_or(CarrierError::InvalidCommitBinding)?;
        let root = GameplayDecisionRoot::from_bytes(content);
        let digest = Sha256::new()
            .chain_update(b"w01.prepare-death.marker.v1")
            .chain_update(binding)
            .finalize();
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&digest[..16]);
        let occurrence = DecisionOccurrenceId::from_bytes(bytes);
        let mut successor = self.clone();
        successor.store.expire_non_ticking(now);
        successor
            .store
            .apply(
                &definition,
                Some(actor),
                ConditionSourceKind::SelfUse,
                &[],
                &ApplicationFacts {
                    now,
                    base_speed: 0,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: false,
                    decision_root: &root,
                    occurrence,
                },
            )
            .map_err(|_| CarrierError::InvalidCommitBinding)?;
        successor.revision = successor
            .revision
            .checked_add(1)
            .ok_or(CarrierError::CapacityArithmeticOverflow)?;
        successor.at = now;
        successor.receipt = None;
        Ok(Some(successor))
    }
}
