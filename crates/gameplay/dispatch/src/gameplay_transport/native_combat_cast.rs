//! The actual Channel cast joins source facts, locked Item reads, player payment,
//! physical HP and the existing owner timer lane. No input here is wire authority.
//! Lock order (SPELL-LOCK-2 §1.2): Spell Owner Lane -> runtime -> player states ->
//! LocalObject door -> attack. The Channel guards are held through preparation, the
//! staged installation and the new-write verdict (S), then released; the `COMMIT`, the
//! post-commit transaction and every write after S run with only the lane held.
//! S answers from reads made before it. A read it misses is noted, the guards are released,
//! the read is made and S starts again, at most [`SPAN_REREADS`] times.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::super::item_spell_augments;
use super::super::rune_use_bridge::LegacyRuneUse;
use super::{
    ChannelSpellStates, check_committed_owner_batch, commit_owner_batch, install_owner_batch,
    stage_player_batch,
};
use crate::ability::AbilityOccurrence;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{QualifiedNativeEntryRoom, SpellTileLookupError};
use crate::durability::DurabilityError;
use crate::durability::admission_journal::party_target_binding::{
    CurrentPartyPresence, CurrentVisibleActorObservation,
};
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_build::{
    BuildChangeRequest, BuildOccurrence, CommittedBuildChange,
};
use crate::durability::spell_item_transaction::{
    SpellItemAuthority, SpellItemError, read_spell_tile_in_transaction,
};
use crate::durability::spell_owner_commit::{SpellLanePermit, SpellWriterPass, UnresolvedLane};
use crate::foundation::{
    ChannelRuntimeV1, CharacterId, CommandRef, ExactActorRef, GameSessionId, MovementFacing,
    MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::channel_journal::Corpses;
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::TilePosition;
use crate::spell::combat_batch::{
    CombatBatchReceipt, Error, LiveActorBinding, OwnerCombatBatch, lower_native,
};
use crate::spell::delayed_execution::{
    CastBinding, SavedNativeOwnerEffect, ScheduleRequest, SpellTimerOccurrence, TimerPayload,
    ValidatedTimerInstall,
};
use crate::spell::formula::FormulaInputs;
use crate::spell::magnitude_owner::PreparedMagnitudeOwner;
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::native::{Facts, Plan};
use crate::spell::native_combat::{
    Direction, ElementalStance, NativeCombatFacts, NativeCombatPlan, NativeTargetFact, TargetKind,
};
use crate::spell::owned_cast_facts::{OwnedCastFacts, OwnedFactsError};
use crate::spell::{Execution, OperationalCastFacts, SpellBook, SpellDefinition};
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_durability::durability::native_world_read::{
    CombatTileFacts, PreparedProjectileMap,
};
use oteryn_gameplay_entities::runtime_actor_carrier::PositionedActorsNear;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_v2::{
    ParameterSpellCastIntent, ParameterSpellCastResult, decode_parameter_spell_cast_result,
    encode_parameter_spell_cast_intent, encode_parameter_spell_cast_result,
};
use oteryn_simulation_determinism::SemanticTimeMicros;
#[path = "native_animate_read.rs"]
mod native_animate_read;
#[path = "native_companion_item_cast.rs"]
mod native_companion_item_cast;

pub(in crate::gameplay_transport) fn direct_companion_spell(spell: &SpellDefinition) -> bool {
    native_companion_item_cast::direct_applicable(spell)
}
#[path = "native_combat_cast/cast_reads.rs"]
mod cast_reads;
#[path = "native_world_item_cast.rs"]
mod native_world_item_cast;
#[path = "ordinary_field_items.rs"]
mod ordinary_field_items;
#[path = "rune_item_cast.rs"]
pub(super) mod rune_item_cast;
pub(in crate::gameplay_transport) use cast_reads::CastReads;
use cast_reads::{cast_tile, projectile_tile};
#[path = "native_combat_cast/from_memory.rs"]
mod from_memory;
pub(in crate::gameplay_transport) use from_memory::{
    CarriedRune, CastGuards, casts_from_the_bag, ground_in_memory,
};
use oteryn_gameplay_spell_rules::dispatch_plans::geometry as cast_plans;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use std::collections::{BTreeMap, BTreeSet};

type AnimateCastGuards<'a> = (
    tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
    tokio::sync::MutexGuard<'a, LocalObjectRuntime>,
);

/// Keep the existing lock order without retaining the runtime while a later
/// owner is contended. The caller must validate its predecessor after this.
fn animate_guards<'a>(
    owner: &'a super::super::ComposedFreshAdmission<'_, '_, '_>,
) -> Result<AnimateCastGuards<'a>, DurabilityError> {
    let runtime = owner
        .runtime
        .try_lock()
        .map_err(|_| DurabilityError::Unavailable)?;
    let states = owner
        .states
        .spell_states
        .try_lock()
        .map_err(|_| DurabilityError::Unavailable)?;
    let objects = owner
        .door
        .try_lock()
        .map_err(|_| DurabilityError::Unavailable)?;
    Ok((runtime, states, objects))
}

/// After a durable COMMIT the attempt must reach its owner turn or be parked by
/// the commit window. Wait for a busy subordinate owner with all guards dropped.
async fn animate_publication_guards<'a>(
    owner: &'a super::super::ComposedFreshAdmission<'_, '_, '_>,
) -> (
    tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
    tokio::sync::MutexGuard<'a, super::super::attack::ChannelAttackStates>,
) {
    loop {
        let runtime = owner.runtime.lock().await;
        let Ok(states) = owner.states.spell_states.try_lock() else {
            drop(runtime);
            drop(owner.states.spell_states.lock().await);
            continue;
        };
        let Ok(attack) = owner.states.attack.try_lock() else {
            drop((states, runtime));
            drop(owner.states.attack.lock().await);
            continue;
        };
        return (runtime, states, attack);
    }
}

fn plan_position(p: TilePosition) -> cast_plans::TilePosition {
    (p.x, p.y, p.floor)
}
fn cast_position(p: cast_plans::TilePosition) -> TilePosition {
    TilePosition {
        x: p.0,
        y: p.1,
        floor: p.2,
    }
}
fn cast_direction(d: cast_plans::Direction) -> Direction {
    match d {
        (0, -1) => Direction::North,
        (1, -1) => Direction::NorthEast,
        (1, 0) => Direction::East,
        (1, 1) => Direction::SouthEast,
        (0, 1) => Direction::South,
        (-1, 1) => Direction::SouthWest,
        (-1, 0) => Direction::West,
        _ => Direction::NorthWest,
    }
}

fn wheel_stage_without_owner(
    wheel: &Value,
    error: OwnedFactsError,
    has_current_wheel: bool,
) -> Result<u8, SpellCastDisposition> {
    oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::wheel_stage_without_owner(
        wheel,
        error == OwnedFactsError::UnavailableWheel,
        has_current_wheel,
    )
    .map_err(|_| SpellCastDisposition::Rejected)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod wheel_consumer_tests {
    use super::*;
    #[test]
    fn missing_wheel_only_keeps_explicit_base_cast_at_stage_zero() {
        assert_eq!(
            wheel_stage_without_owner(
                &json!({"stage_zero":"base_cast"}),
                OwnedFactsError::UnavailableWheel,
                false
            ),
            Ok(0)
        );
        for policy in [
            json!({"stage_zero":"reject_before_costs"}),
            json!({}),
            json!({"stage_zero":"invented"}),
        ] {
            assert_eq!(
                wheel_stage_without_owner(&policy, OwnedFactsError::UnavailableWheel, false),
                Err(SpellCastDisposition::Rejected)
            );
        }
        assert_eq!(
            wheel_stage_without_owner(
                &json!({"stage_zero":"base_cast"}),
                OwnedFactsError::StaleBinding,
                false
            ),
            Err(SpellCastDisposition::Rejected)
        );
        assert_eq!(
            wheel_stage_without_owner(
                &json!({"stage_zero":"base_cast"}),
                OwnedFactsError::UnavailableWheel,
                true
            ),
            Err(SpellCastDisposition::Rejected)
        );
    }
}

/// Candidate work budget: exceeding it refuses the whole cast, never clips its area/chain.
const MAX_WORLD_TILES: usize = 4096;
const MAX_SIGHT_DISTANCE: u32 = 64;
/// How far around the caster a cast looks for actors. Its targets stand within
/// [`MAX_SIGHT_DISTANCE`], a chain or a Carnage kill reaches a few tiles past the last of them,
/// and nothing farther has a say in the cast.
const CAST_ROSTER_REACH: u16 = 96;

/// The players and creatures a cast of `caster` can have to do with.
pub(super) fn cast_roster(
    runtime: &ChannelRuntimeV1,
    caster: ExactActorRef,
) -> Result<PositionedActorsNear, SpellCastDisposition> {
    let at = runtime
        .read_actor_position(caster)
        .map_err(|_| SpellCastDisposition::Rejected)?
        .position();
    cast_roster_at(runtime, at)
}

fn cast_roster_at(
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> Result<PositionedActorsNear, SpellCastDisposition> {
    runtime
        .positioned_actors_near(at, CAST_ROSTER_REACH)
        .map_err(|_| SpellCastDisposition::Rejected)
}

/// The creatures of `roster` on the caster's floor. A cast hits nobody on another floor.
pub(super) fn roster_creatures(
    runtime: &ChannelRuntimeV1,
    roster: &PositionedActorsNear,
) -> Result<Vec<crate::foundation::CompanionSnapshot>, SpellCastDisposition> {
    let floor = roster.centre().floor;
    roster
        .iter()
        .filter(|(_, at, session)| session.is_none() && at.position().floor == floor)
        .map(|(actor, _, _)| {
            runtime
                .companion_snapshot(*actor)
                .map_err(|_| SpellCastDisposition::Rejected)
        })
        .collect()
}

/// The states a cast rests on: those of the players in `roster`, who are all it can hit, and of
/// the players whose creatures stand in it. The other players of the Channel are not copied.
pub(super) fn roster_players(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    caster: ExactActorRef,
    roster: &PositionedActorsNear,
    creatures: &[crate::foundation::CompanionSnapshot],
) -> Vec<(ExactActorRef, GameSessionId, PlayerSpellState)> {
    let masters = creatures
        .iter()
        .filter_map(|creature| creature.state.master.map(|master| master.actor));
    let named = roster
        .iter()
        .filter(|(_, _, session)| session.is_some())
        .map(|(actor, _, _)| *actor)
        .chain(masters)
        .chain(std::iter::once(caster))
        .map(|actor| actor.actor_local_id())
        .collect::<BTreeSet<_>>();
    states
        .actors
        .iter()
        .filter(|(actor, session, _)| {
            named.contains(&actor.actor_local_id())
                && states.get(runtime, *actor, *session).is_some()
        })
        .cloned()
        .collect()
}
/// The guarded S verdict refused a new write; only this error proves the refusal.
const NATIVE_NEW_WRITE_REFUSED: &str = "native new-write source eligibility changed";

#[path = "ordinary_combat.rs"]
pub(in crate::gameplay_transport) mod ordinary_combat;

/// One original normalized attempt on the existing caster owner. It is retained
/// before the first potentially committing SQL await, never reconstructed on retry.
#[derive(Debug)]
pub struct PendingNativeCast {
    actor: ExactActorRef,
    session: GameSessionId,
    intent: SpellCastIntent,
    rune: Option<ItemSpellCastIntent>,
    legacy: Option<LegacyRuneUse>,
    parameter: Option<ParameterSpellCastIntent>,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    prepared: PreparedNativeCombatCast,
    owned: OwnedCastFacts,
    request: crate::durability::spell_items_abi::SpellItemTransactionRequest,
    bounty_leech: Vec<crate::gameplay_transport::task_board::bounty_talisman::SpellLeech>,
    pvp_protection: crate::gameplay_transport::pvp_live::SpellProtection,
    expired_spell_equipment: Vec<GameSessionId>,
}

#[derive(Debug)]
pub(in crate::gameplay_transport) enum NativeCastDispatch {
    NotApplicable,
    Outcome(super::SpellCastOutcome),
    /// A legacy USE refusal retains its registered result encoding.
    RuneRefused(oteryn_protocol_oteryn::world_object::UseDisposition),
    /// The FND owner must keep the original command outstanding, without terminal rejection.
    Pending,
}

/// The identity of a native attempt in its pending marker (§1.4): the original intent with its
/// rune and parameter forms.
pub type NativeMarkerIntent = (
    SpellCastIntent,
    Option<ItemSpellCastIntent>,
    Option<ParameterSpellCastIntent>,
    Option<LegacyRuneUse>,
);

/// The complete attempt of a committing writer, parked in the spell lane's `unresolved` record
/// (ARCH-SPELL-LOCK-2 §1.6) when its `COMMIT` succeeded, or may have, without an install. Each
/// variant holds its install fields by value.
#[derive(Debug)]
pub enum UnresolvedSpellCommit {
    ElementalArrival(Box<super::super::loop_move::elemental_arrival::PendingElementalArrival>),
    Enchanting(Box<super::super::item_craft::enchanting::PendingEnchanting>),
    PlayerField(Box<super::player_field::PendingPlayerField>),
    FieldRemoval(Box<super::super::field_removal::PendingFieldRemoval>),
    Ranged(Box<super::super::attack::ranged::PendingShot>),
    ConditionPotion(Box<super::super::item_use::condition_potions::PendingConditionPotion>),
    /// The item gate and ingress ledger retain the exact USE for reconnect recovery.
    KooldownAidReadCancelled,
    Pvp(Box<super::super::pvp_live::PendingPvpHit>),
    Native(Box<PendingNativeCast>),
    WorldItem(Box<super::world_item_cast::PreparedWorldItemCast>),
    Parameter(Box<super::parameter_cast::PreparedParameterCast>),
    Familiar(Box<super::familiar_cast::PreparedFamiliarCast>),
    /// A resolution was dropped while the attempt sat in its caster's pending marker.
    InMarker(ParkedMarker),
}

/// The pending-marker list that holds an attempt during its resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParkedMarkerKind {
    Native,
    WorldItem,
    Parameter,
    Familiar,
}

/// The caster's pending marker that holds a resolving attempt (§1.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParkedMarker {
    pub kind: ParkedMarkerKind,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
}

/// Keeps the lane fenced across the awaits of a resolution (§1.6). From the move of the parked
/// attempt into its caster's marker until the resolver installs, releases or parks it, dropping
/// the resolution (a cancelled task) parks a reference to that marker, so no other key-33 writer
/// takes the lane while the attempt may be committed and is not installed.
struct ResolutionFence {
    permit: Option<SpellLanePermit>,
    marker: Option<ParkedMarker>,
}

impl ResolutionFence {
    fn permit(&mut self) -> &mut SpellLanePermit {
        match self.permit.as_mut() {
            Some(permit) => permit,
            None => unreachable!("a resolution fence holds its permit until it finishes"),
        }
    }

    /// The resolver returned: its own exit already installed, released or parked the attempt.
    fn finish(mut self) -> SpellLanePermit {
        self.marker = None;
        match self.permit.take() {
            Some(permit) => permit,
            None => unreachable!("a resolution fence holds its permit until it finishes"),
        }
    }
}

impl Drop for ResolutionFence {
    fn drop(&mut self) {
        if let (Some(permit), Some(marker)) = (self.permit.as_mut(), self.marker.take())
            && !permit.has_unresolved()
        {
            permit
                .open_commit_window(marker, UnresolvedSpellCommit::park_marker)
                .park();
        }
    }
}

impl UnresolvedSpellCommit {
    fn park_marker(marker: ParkedMarker) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::InMarker(marker))
    }
    /// The reference a cancelled writer pass parks for its caster's marker (§1.6).
    pub fn park_vacant(
        kind: ParkedMarkerKind,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Box<dyn std::any::Any + Send> {
        Self::park_marker(ParkedMarker {
            kind,
            actor,
            session,
        })
    }
    pub fn park_native(attempt: PendingNativeCast) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::Native(Box::new(attempt)))
    }
    pub fn park_world_item(
        attempt: super::world_item_cast::PreparedWorldItemCast,
    ) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::WorldItem(Box::new(attempt)))
    }
    pub fn park_parameter(
        attempt: super::parameter_cast::PreparedParameterCast,
    ) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::Parameter(Box::new(attempt)))
    }
    pub fn park_familiar(
        attempt: super::familiar_cast::PreparedFamiliarCast,
    ) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::Familiar(Box::new(attempt)))
    }
}

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    /// Take the Channel spell lane and resolve its retained work before dispatch.
    /// Erase the future because those resolvers can reenter writer paths.
    pub(in crate::gameplay_transport) fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        Box::pin(self.queued_spell_lane())
    }

    /// [`Self::spell_lane_permit`] for a cast, which can refuse the player's command: it stops
    /// waiting for a lane that another writer holds when the command's holder window ends.
    /// Most other callers have no answer for that end, so they wait as long as the lane is held.
    pub(in crate::gameplay_transport) fn cast_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        Box::pin(self.wait_for_spell_lane(true))
    }

    pub(in crate::gameplay_transport) fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>
    {
        Box::pin(self.queued_spell_lane_permit())
    }

    pub(in crate::gameplay_transport) async fn queued_spell_lane_permit(
        &self,
    ) -> Option<SpellLanePermit> {
        self.queued_spell_lane().await.ok()
    }

    pub(in crate::gameplay_transport) async fn queued_spell_lane(
        &self,
    ) -> Result<SpellLanePermit, DurabilityError> {
        self.wait_for_spell_lane(false).await
    }

    async fn wait_for_spell_lane(&self, bounded: bool) -> Result<SpellLanePermit, DurabilityError> {
        use super::super::{AdmissionRefusal, AdmissionRetryBudget, CheckoutOutcome};
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            // A first-run command has no holder deadline, so without the budget's deadline it
            // waits for a lane that another writer holds until that writer releases it. A
            // cancelled wait leaves the lane as it was.
            let attempt: std::pin::Pin<Box<dyn std::future::Future<Output = _> + Send + '_>> =
                if bounded {
                    Box::pin(crate::durability::with_holder_deadline(
                        budget.deadline,
                        self.try_spell_lane_permit(),
                    ))
                } else {
                    self.try_spell_lane_permit()
                };
            let (attempt, flagged) = super::super::observe_parking(attempt).await;
            let error = match attempt.checkout_outcome() {
                // A holder refusal that a later attempt recovered from must not park, and so
                // repeat, the command which now runs under this permit.
                CheckoutOutcome::Acquired(permit) => return Ok(permit),
                CheckoutOutcome::Busy(_)
                    if budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await =>
                {
                    continue;
                }
                CheckoutOutcome::Busy(busy) => {
                    crate::durability::note_refused_lane_wait();
                    DurabilityError::HolderBusy(busy)
                }
                CheckoutOutcome::Failed(error) => error,
            };
            if let Some(busy) = flagged {
                super::super::flag_busy(busy);
            }
            return Err(error);
        }
    }

    pub(in crate::gameplay_transport) fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = super::super::CheckoutResult<SpellLanePermit>>
                + Send
                + '_,
        >,
    > {
        use super::super::{CheckoutOutcome, CheckoutResult, LaneStepError};
        Box::pin(async move {
            let (result, refused) = crate::durability::observe_checkout_refusal(async {
                #[cfg(test)]
                let _ = SPELL_LANE_WAIT.try_with(|waiting| waiting.notify_one());
                let acquire = self
                    .root
                    .without_holder_reservation(self.spell_lane.acquire());
                let acquired = match crate::durability::holder_deadline() {
                    Some(deadline) => match tokio::time::timeout_at(deadline, acquire).await {
                        Ok(acquired) => acquired,
                        Err(_) => {
                            return CheckoutOutcome::Busy(crate::durability::HolderBusy::deadline());
                        }
                    },
                    None => acquire.await,
                };
                let permit = match acquired {
                    Ok(permit) => permit,
                    Err(unresolved) => match self
                        .resolve_unresolved_spell_commit(unresolved)
                        .await
                        .checkout_outcome()
                    {
                        CheckoutOutcome::Acquired(permit) => permit,
                        CheckoutOutcome::Busy(busy) => return CheckoutOutcome::Busy(busy),
                        CheckoutOutcome::Failed(error) => return CheckoutOutcome::Failed(error),
                    },
                };
                if permit.has_unresolved() {
                    return CheckoutOutcome::Failed(DurabilityError::Unavailable);
                }
                match CheckoutResult::classify(self.resolve_player_trades(&permit).await)
                    .checkout_outcome()
                {
                    CheckoutOutcome::Acquired(()) => {}
                    CheckoutOutcome::Busy(busy) => return CheckoutOutcome::Busy(busy),
                    CheckoutOutcome::Failed(error) => return CheckoutOutcome::Failed(error),
                }
                match CheckoutResult::classify(self.resolve_primal_pod_steps(&permit).await)
                    .checkout_outcome()
                {
                    CheckoutOutcome::Acquired(()) => {}
                    CheckoutOutcome::Busy(busy) => return CheckoutOutcome::Busy(busy),
                    CheckoutOutcome::Failed(error) => return CheckoutOutcome::Failed(error),
                }
                match self.resolve_cloak_blood_steps(&permit).await {
                    Ok(true) => {}
                    Ok(false) => return CheckoutOutcome::Failed(DurabilityError::Unavailable),
                    Err(busy) => return CheckoutOutcome::Busy(busy),
                }
                match self.resolve_spite_steps(&permit).await {
                    Ok(true) => {}
                    Ok(false) | Err(LaneStepError::Unavailable) => {
                        return CheckoutOutcome::Failed(DurabilityError::Unavailable);
                    }
                    Err(LaneStepError::Busy(busy)) => return CheckoutOutcome::Busy(busy),
                }
                if super::super::loop_move::refresh_herald_rune_fields(self)
                    .await
                    .is_none()
                {
                    return CheckoutOutcome::Failed(DurabilityError::Unavailable);
                }
                CheckoutOutcome::Acquired(permit)
            })
            .await;
            CheckoutResult::from_outcome(if let Some(busy) = refused {
                CheckoutOutcome::Busy(busy)
            } else {
                result
            })
        })
    }
    /// Resumes the parked writer's own retained retry path under the lane (§1.6): it installs a
    /// committed attempt, commits an uncommitted one in a new commit window, releases only on a
    /// definite rejection that path proves, and parks again on any other exit. The resolvers
    /// never call [`Self::spell_lane_permit`].
    async fn resolve_unresolved_spell_commit(
        &self,
        unresolved: UnresolvedLane,
    ) -> super::super::CheckoutResult<SpellLanePermit> {
        use super::super::{CheckoutOutcome, CheckoutResult};
        let acquired = |permit| CheckoutResult::from_outcome(CheckoutOutcome::Acquired(permit));
        // Locked while the attempt is still parked in the lane, so a cancellation here keeps it
        // there; the move into the caster's marker below has no await.
        let mut states = self.states.spell_states.lock().await;
        let (mut permit, attempt) = unresolved.into_resolution();
        let attempt = match attempt.downcast::<UnresolvedSpellCommit>() {
            Ok(attempt) => *attempt,
            Err(other) => {
                drop(states);
                permit
                    .open_commit_window(other, std::convert::identity)
                    .park();
                log_unresolved_spell_commit(self.emit, &permit, "unknown", "foreign_attempt");
                return acquired(permit);
            }
        };
        let marker = match attempt {
            UnresolvedSpellCommit::ElementalArrival(pending) => {
                drop(states);
                self.resolve_elemental_arrival(&mut permit, *pending).await;
                return acquired(permit);
            }
            UnresolvedSpellCommit::Enchanting(pending) => {
                drop(states);
                self.resolve_enchanting(&mut permit, *pending).await;
                return acquired(permit);
            }
            UnresolvedSpellCommit::PlayerField(pending) => {
                drop(states);
                return CheckoutResult::classify(self.resolve_player_field(permit, *pending).await);
            }
            UnresolvedSpellCommit::FieldRemoval(removal) => {
                drop(states);
                return CheckoutResult::from_outcome(
                    match self
                        .resolve_field_removal(&mut permit, *removal)
                        .await
                        .checkout_outcome()
                    {
                        CheckoutOutcome::Acquired(()) => CheckoutOutcome::Acquired(permit),
                        CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
                        CheckoutOutcome::Failed(error) => CheckoutOutcome::Failed(error),
                    },
                );
            }
            UnresolvedSpellCommit::Ranged(attempt) => {
                drop(states);
                self.resolve_ranged_shot(&mut permit, *attempt).await;
                return acquired(permit);
            }
            UnresolvedSpellCommit::ConditionPotion(attempt) => {
                drop(states);
                return match self
                    .resolve_condition_potion_attempt(&mut permit, *attempt)
                    .await
                {
                    Ok(()) => acquired(permit),
                    Err(error) => CheckoutResult::classify(Err(error)),
                };
            }
            UnresolvedSpellCommit::KooldownAidReadCancelled => return acquired(permit),
            UnresolvedSpellCommit::Pvp(hit) => {
                drop(states);
                self.resolve_pvp_hit(&mut permit, *hit).await;
                return acquired(permit);
            }
            UnresolvedSpellCommit::Native(attempt) => restore_parked_native(&mut states, *attempt),
            UnresolvedSpellCommit::WorldItem(attempt) => {
                super::world_item_cast::restore_parked_world_items(&mut states, *attempt)
            }
            UnresolvedSpellCommit::Parameter(attempt) => {
                super::parameter_cast::restore_parked_parameter(&mut states, *attempt)
            }
            UnresolvedSpellCommit::Familiar(attempt) => {
                super::familiar_cast::restore_parked_familiar(&mut states, *attempt)
            }
            UnresolvedSpellCommit::InMarker(marker) => marker,
        };
        drop(states);
        let mut fence = ResolutionFence {
            permit: Some(permit),
            marker: Some(marker),
        };
        let (actor, session) = (marker.actor, marker.session);
        let lane = fence.permit();
        let (writer, outcome) = match marker.kind {
            ParkedMarkerKind::Native => (
                "native",
                self.resolve_parked_native(lane, actor, session).await,
            ),
            ParkedMarkerKind::WorldItem => (
                "world_item",
                self.resolve_parked_world_items(lane, actor, session).await,
            ),
            ParkedMarkerKind::Parameter => (
                "parameter",
                self.resolve_parked_parameter(lane, actor, session).await,
            ),
            ParkedMarkerKind::Familiar => (
                "familiar",
                self.resolve_parked_familiar(lane, actor, session).await,
            ),
        };
        let permit = fence.finish();
        if permit.has_unresolved() {
            log_unresolved_spell_commit(self.emit, &permit, writer, outcome);
        }
        acquired(permit)
    }
}

/// Moves a parked native attempt into its caster's marker for the resolution (§1.6).
fn restore_parked_native(
    states: &mut ChannelSpellStates,
    attempt: PendingNativeCast,
) -> ParkedMarker {
    let (actor, session, command) = (
        attempt.actor,
        attempt.session,
        attempt.prepared.batch.command,
    );
    let intent: NativeMarkerIntent = (
        attempt.intent,
        attempt.rune,
        attempt.parameter.clone(),
        attempt.legacy.clone(),
    );
    super::PendingSpellMarker::restore(
        &mut states.pending_native,
        actor,
        session,
        command,
        intent,
        attempt,
    );
    ParkedMarker {
        kind: ParkedMarkerKind::Native,
        actor,
        session,
    }
}

/// A resolution that a retry cannot complete keeps the lane fenced until a Channel reload.
fn log_unresolved_spell_commit(
    emit: fn(&str, &oteryn_error_codes::Line<'_>),
    _permit: &SpellLanePermit,
    writer: &str,
    outcome: &str,
) {
    let detail = format!("writer={writer} outcome={outcome}");
    emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Error,
            "spell_lane",
            "unresolved_spell_commit_kept",
        )
        .detail(&detail),
    );
}

/// Who runs a cast pass. Only a fresh foreground cast may be refused before it starts; the
/// other callers resolve an original whose outcome is still owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastCaller {
    Foreground,
    /// An item use, which answers with the USE dispositions.
    Rune,
    Reconcile,
}

impl CastCaller {
    /// Keeps the command outstanding, which ends a foreground connection without a reply. The
    /// line names the exit for the operator.
    pub(in crate::gameplay_transport) fn keep_pending(
        self,
        exit: &'static str,
        reason: &'static str,
    ) -> NativeCastDispatch {
        if self != Self::Reconcile {
            crate::gameplay_transport::operator_event(&format!(
                "event=spell_cast_pending exit={exit} reason={reason}"
            ));
        }
        NativeCastDispatch::Pending
    }
}

/// The holder or its pass deadline ended the step, so no owner write can have started.
pub(in crate::gameplay_transport) fn is_cast_contention(error: &CharacterAuthorityError) -> bool {
    matches!(error, CharacterAuthorityError::Unavailable(error)
        if error.is_holder_unavailable()
            || matches!(error, DurabilityError::RootPassDeadlineExceeded))
}

/// After the marker is settled: no commit of this caster is owed and the cast's own fence
/// still names the live owner.
pub(in crate::gameplay_transport) fn still_owns_cast(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    attacker: CharacterId,
    fence: &crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> bool {
    !states.has_pending_spell_commit(actor, session)
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id() == attacker
                    && lease.generation() == fence.character_lease_generation
            })
}

pub(in crate::gameplay_transport) fn authority_error_token(
    error: &CharacterAuthorityError,
) -> &'static str {
    match error {
        CharacterAuthorityError::Rejected => "rejected",
        CharacterAuthorityError::Conflict => "conflict",
        CharacterAuthorityError::NameUnavailable => "name_unavailable",
        CharacterAuthorityError::Unavailable(error) => {
            crate::gameplay_transport::durability_error_token(error)
        }
    }
}

/// The outcome token a resolver logs when its attempt stays parked.
pub fn dispatch_outcome_token(dispatch: &NativeCastDispatch) -> &'static str {
    match dispatch {
        NativeCastDispatch::NotApplicable => "not_applicable",
        NativeCastDispatch::Pending => "pending",
        NativeCastDispatch::RuneRefused(_) => "refused",
        NativeCastDispatch::Outcome(outcome) => match outcome.disposition {
            SpellCastDisposition::Cast => "cast",
            _ => "refused",
        },
    }
}

impl ChannelSpellStates {
    pub fn has_pending_native(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending_native.iter().any(|p| p.is_for(actor, session))
    }
}

#[path = "native_combat_cast/outgoing_charms.rs"]
mod outgoing_charms;
pub(in crate::gameplay_transport) use outgoing_charms::{due_candidates, prepare_due_children};

#[derive(Debug)]
pub struct PreparedNativeCombatCast {
    shield_slam_debuff:
        Option<oteryn_gameplay_spell_rules::native_actor_states::NextAutoAttackEffect>,
    outgoing_charms: Option<outgoing_charms::PreparedOutgoingCharms>,
    leech_inputs: Vec<item_spell_augments::leech_projection::Target>,
    item_spell_leech: (u32, u32),
    corpse_companion: Option<native_companion_item_cast::PreparedCorpseCompanionState>,
    direct_companion: Option<native_companion_item_cast::PreparedDirectCompanionState>,
    field_policy_revision: Option<String>,
    carried_target: Option<native_world_item_cast::CarriedTargetBinding>,
    item_operations: Vec<crate::durability::spell_items_abi::SpellItemOperation>,
    item_creations: Vec<ordinary_combat::OrdinaryItemCreation>,
    party: Option<super::super::party_spell_owner::SourcePartyWorld>,
    before: PlayerSpellState,
    paid: PlayerSpellState,
    batch: OwnerCombatBatch,
    tile_facts: BTreeMap<TilePosition, TileFlags>,
    roster: PositionedActorsNear,
    training: PreparedPlayerTraining,
    timers: Option<ValidatedTimerInstall>,
    // Keep the expanded numerical owner out of every cast/reconciliation future frame.
    magnitude: Option<Box<PreparedMagnitudeOwner>>,
    facts_binding: crate::spell::owned_cast_facts::CastFactsBinding,
    creatures: Vec<crate::foundation::CompanionSnapshot>,
    players: Vec<(ExactActorRef, GameSessionId, PlayerSpellState)>,
    equipment: crate::durability::character_equipment::EquipmentSnapshot,
    presentation: Option<super::super::spell_presentations::PreparedPresentation>,
    installation: Option<PreparedOwnerInstallation>,
}
#[derive(Debug)]
struct PreparedOwnerInstallation {
    physical: crate::foundation::StagedSpellBatch,
    player: super::PlayerBatchPreflight,
    paid: PlayerSpellState,
}
impl PreparedNativeCombatCast {
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    fn current_connection_binding(
        &self,
        runtime: &ChannelRuntimeV1,
        owned: &OwnedCastFacts,
        reconnect: Option<
            &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
        >,
    ) -> Result<crate::spell::owned_cast_facts::CastFactsBinding, Error> {
        let mut expected = self.facts_binding.clone();
        if owned.binding().connection_generation != expected.connection_generation {
            let actual = runtime.binding();
            let character = crate::domain::CharacterId::from_bytes(self.facts_binding.character)
                .map_err(|_| Error::InvalidBatch)?;
            if !reconnect.is_some_and(|proof| {
                proof.matches(
                    crate::foundation::ConnectionGeneration::new(expected.connection_generation)
                        .expect("qualified original connection"),
                    crate::foundation::ConnectionGeneration::new(
                        owned.binding().connection_generation,
                    )
                    .expect("qualified current connection"),
                    self.batch.command,
                    character,
                    self.batch.current_lease_generation,
                    actual.runtime_scope(),
                    actual.scope_generation().get(),
                )
            }) {
                return Err(Error::SnapshotChanged);
            }
            expected.connection_generation = owned.binding().connection_generation;
        }
        Ok(expected)
    }
    /// Invoked by the source writer only on its NEW-write branch, before its first INSERT.
    /// A genuine historical receipt instead completes the already accepted immutable decision.
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    fn validate_new_write(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        owned: &OwnedCastFacts,
        original_owned: &OwnedCastFacts,
        spell: &SpellDefinition,
        now: u64,
        reconnect: Option<
            &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
        >,
    ) -> Result<(), Error> {
        owned
            .check_current_access(spell, now)
            .map_err(|_| Error::InvalidBatch)?;
        if owned.binding() != &self.current_connection_binding(runtime, owned, reconnect)?
            || owned.wheel_revision() != original_owned.wheel_revision()
            || states.get(
                runtime,
                self.batch.caster,
                self.batch.command.game_session_id(),
            ) != Some(&self.before)
        {
            return Err(Error::SnapshotChanged);
        }
        runtime.validate_positioned_actors_near(&self.roster)?;
        for creature in &self.creatures {
            runtime.validate_companion_snapshot(creature)?;
        }
        for (actor, session, before) in &self.players {
            if states.get(runtime, *actor, *session) != Some(before) {
                return Err(Error::SnapshotChanged);
            }
        }
        if let Some(magnitude) = &self.magnitude {
            magnitude.validate_current_with_lookup(
                runtime,
                &self.before,
                owned.magnitude().ok_or(Error::InvalidBatch)?,
                &|actor| {
                    self.players
                        .iter()
                        .find(|(a, _, _)| *a == actor)
                        .map(|(_, _, p)| p)
                },
            )?;
        }
        Ok(())
    }
    /// All bounded owner allocations happen before the source cost transaction can COMMIT.
    /// A retained unknown outcome refreshes these proofs before any retry of durable work.
    fn stage_installation(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        bounty_leech: &[crate::gameplay_transport::task_board::bounty_talisman::SpellLeech],
    ) -> Result<(), Error> {
        if let Some(companion) = self.direct_companion.as_mut() {
            companion
                .reservation
                .reserve_physical(runtime)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        if let Some(companion) = self.corpse_companion.as_mut() {
            companion
                .spawn
                .reserve_physical(runtime)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        if let Some(timers) = self.timers.as_mut() {
            timers
                .refresh_current(
                    states.spell_timers.as_ref().ok_or(Error::InvalidBatch)?,
                    runtime.owner_fence()?,
                    &self.batch,
                )
                .map_err(|_| Error::SnapshotChanged)?;
        }
        let physical_batch = self
            .outgoing_charms
            .as_ref()
            .map_or(&self.batch, |charms| &charms.batch);
        if let Some(charms) = &self.outgoing_charms {
            charms.validate_fatal_holds(states)?;
        }
        let mut physical = match self
            .outgoing_charms
            .as_ref()
            .and_then(|charms| charms.children.as_ref())
        {
            Some(children) => runtime.stage_spell_batch_with_children(physical_batch, children)?,
            None => runtime.stage_spell_batch(physical_batch)?,
        };
        let mut player = super::stage_player_batch_with_magnitude(
            runtime,
            states,
            &self.batch,
            Some(self.paid.clone()),
            self.magnitude.as_deref(),
        )
        .map_err(|_| Error::PlayerVitalsOwnerRequired)?;
        if self
            .outgoing_charms
            .as_ref()
            .is_some_and(|charms| charms.children.is_some())
        {
            player.join_charm_children(physical_batch)?;
        }
        player.stage_item_spell_leech(runtime, &physical, &self.leech_inputs, bounty_leech)?;
        // A committed-but-uninstalled attempt retains its original legality grant and death
        // identity. A new-write verdict may replace the grant after fresh qualification.
        if let Some(original) = self.installation.as_ref() {
            player.pvp_locks.clone_from(&original.player.pvp_locks);
            player.deaths.clone_from(&original.player.deaths);
        }
        states
            .deaths
            .try_reserve(self.batch.effects.len())
            .map_err(|_| Error::InvalidBatch)?;
        states
            .pvp_locks
            .try_reserve(self.batch.effects.len().saturating_mul(2).saturating_add(1))
            .map_err(|_| Error::InvalidBatch)?;
        runtime.reserve_spell_batch(&mut physical)?;
        self.installation = Some(PreparedOwnerInstallation {
            physical,
            player,
            paid: self.paid.clone(),
        });
        if let Some(presentation) = &self.presentation {
            states
                .presentations
                .as_mut()
                .ok_or(Error::InvalidBatch)?
                .hold_prepared_before_sql(runtime, presentation, &self.batch)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        Ok(())
    }
    pub fn training_request(&self) -> Option<&BuildChangeRequest> {
        self.training.request()
    }
    pub fn batch(&self) -> &OwnerCombatBatch {
        &self.batch
    }
    /// Phase 1 of the commit (ARCH-SPELL-LOCK-2 §1.6): every check, borrowing only. It changes
    /// no runtime slot, player state, staged batch, training or companion reservation, so a
    /// refusal leaves the attempt fully retained for its retry.
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    pub fn check_commit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        owned: &OwnedCastFacts,
        receipt: Option<&CommittedBuildChange>,
        companion_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedCompanionAcquisition,
        >,
        direct_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedDirectCompanionAcquisition,
        >,
        reconnect: Option<
            &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
        >,
    ) -> Result<CheckedNativeCommit, Error> {
        let current = states
            .get(
                runtime,
                self.batch.caster,
                self.batch.command.game_session_id(),
            )
            .ok_or(Error::SnapshotChanged)?;
        let mut expected_binding = self.current_connection_binding(runtime, owned, reconnect)?;
        if let Some(receipt) = receipt {
            if receipt.original_character_revision.get() != expected_binding.character_revision
                || receipt.after != *owned.durable_build()
            {
                return Err(Error::SnapshotChanged);
            }
            expected_binding.character_revision = receipt.committed_character_revision.get();
        }
        expected_binding.equipment_revision = self.equipment.revision;
        let current_equipment = owned.equipment();
        if current != &self.before
            || owned.binding() != &expected_binding
            || current_equipment.character != self.equipment.character
            || current_equipment.content_digest != self.equipment.content_digest
            || current_equipment.revision != self.equipment.revision
            || current_equipment.combat_mode != self.equipment.combat_mode
            || current_equipment.items != self.equipment.items
        {
            return Err(Error::SnapshotChanged);
        }
        for creature in &self.creatures {
            if !self
                .batch
                .effects
                .iter()
                .any(|e| e.target == creature.actor)
            {
                continue;
            }
            if runtime.validate_companion_snapshot(creature).is_err() {
                return Err(Error::SnapshotChanged);
            }
        }
        for (actor, session, before) in &self.players {
            if *actor != self.batch.caster && !self.batch.effects.iter().any(|e| e.target == *actor)
            {
                continue;
            }
            if states.get(runtime, *actor, *session) != Some(before) {
                return Err(Error::SnapshotChanged);
            }
        }
        if self.timers.is_some() && states.spell_timers.is_none() {
            return Err(Error::InvalidBatch);
        }
        if let Some(proof) = &self.timers {
            proof
                .validate_current(
                    states.spell_timers.as_ref().ok_or(Error::InvalidBatch)?,
                    runtime.owner_fence()?,
                    &self.batch,
                )
                .map_err(|_| Error::SnapshotChanged)?;
        }
        if let Some(proof) = &self.presentation {
            states
                .presentations
                .as_ref()
                .ok_or(Error::InvalidBatch)?
                .validate_prepared(runtime, proof, &self.batch)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        let installation = self.installation.as_ref().ok_or(Error::InvalidBatch)?;
        runtime.validate_staged_spell_batch(&installation.physical)?;
        if let Some(companion) = self.direct_companion.as_ref() {
            companion
                .reservation
                .validate_current(runtime, &companion.restrictions)
                .map_err(|_| Error::SnapshotChanged)?;
            if !direct_receipt
                .is_some_and(|receipt| receipt.matches_reservation(&companion.reservation))
            {
                return Err(Error::InvalidBatch);
            }
        }
        if let Some(companion) = self.corpse_companion.as_ref() {
            companion
                .spawn
                .validate_current(runtime, &companion.restrictions)
                .map_err(|_| Error::SnapshotChanged)?;
            if !companion_receipt.is_some_and(|receipt| receipt.matches_spawn(&companion.spawn)) {
                return Err(Error::InvalidBatch);
            }
        }
        let anchor = self.batch.anchor.as_ref().ok_or(Error::InvalidAnchor)?;
        self.training
            .check_install(current, &installation.paid, anchor, receipt)
            .map_err(|_| Error::InvalidAnchor)?;
        let preview = self
            .training
            .qualified_preview(&installation.paid)
            .map_err(|_| Error::InvalidAnchor)?;
        installation
            .player
            .check_rebind_training(runtime, states, &preview)
            .map_err(|_| Error::InvalidAnchor)?;
        if let Some(charms) = &self.outgoing_charms {
            charms.validate_fatal_holds(states)?;
        }
        let owner = check_committed_owner_batch(
            runtime,
            states,
            &installation.physical,
            Some(&installation.player),
        )?;
        Ok(CheckedNativeCommit { owner })
    }
    /// Phase 2: the infallible install, only after [`Self::check_commit`] passed under the same
    /// held runtime and player-state guards, with the same receipts.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; phase 1 proved every slot, receipt and owner"
    )]
    pub fn install_commit(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        checked: CheckedNativeCommit,
        companion_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedCompanionAcquisition,
        >,
        direct_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedDirectCompanionAcquisition,
        >,
    ) -> CombatBatchReceipt {
        let mut installation = self
            .installation
            .take()
            .expect("validated preallocated owner installation");
        self.training.install_into(&mut installation.paid);
        installation
            .player
            .install_rebind_training(installation.paid);
        let result = install_owner_batch(
            runtime,
            states,
            installation.physical,
            Some(installation.player),
            checked.owner,
        );
        #[cfg(feature = "qualification-cast-evidence")]
        if result.applied
            && let Some(magnitude) = &self.magnitude
        {
            let session = crate::gameplay_transport::format_connection_trace(
                *result.command.game_session_id().as_bytes(),
            );
            let command = result.command.command_id().get();
            for damage in magnitude.damage_components() {
                let Some((ordinal, evidence)) = damage.base_damage_evidence() else {
                    continue;
                };
                let mut hits = result.effects.iter().filter_map(|effect| {
                    (effect.target == damage.target)
                        .then(|| {
                            effect
                                .health
                                .and_then(|health| health.committed_health_loss())
                        })
                        .flatten()
                        .map(|loss| (effect.sub_ordinal, loss))
                });
                let Some((_, committed)) = hits.find(|(id, _)| *id == ordinal) else {
                    continue;
                };
                let committed_hits = result
                    .effects
                    .iter()
                    .filter(|effect| {
                        effect.target == damage.target
                            && effect
                                .health
                                .is_some_and(|health| health.committed_health_loss().is_some())
                    })
                    .count();
                let target = crate::gameplay_transport::format_connection_trace(
                    damage.target.placement_identity(),
                );
                let generation = damage.target.actor_local_generation();
                use oteryn_error_codes::{FieldValue, Level, Line};
                if let Some(roll) = evidence.harmony {
                    let line = Line::new(Level::Warn, "gameplay_transport", "c12_harmony_damage")
                        .field("session", FieldValue::Token(&session))
                        .field("command", FieldValue::U64(command))
                        .field("target", FieldValue::Token(&target))
                        .field("generation", FieldValue::U64(generation))
                        .field("pre_harmony_low", FieldValue::U64(roll.low))
                        .field("pre_harmony_high", FieldValue::U64(roll.high))
                        .field("multiplier_numerator", FieldValue::U64(roll.numerator))
                        .field(
                            "multiplier_denominator",
                            FieldValue::U64(crate::spell::harmony::MULTIPLIER_DENOMINATOR),
                        )
                        .field("rolled_damage", FieldValue::U64(roll.rolled))
                        .field("committed_damage", FieldValue::Owned(committed.to_string()));
                    oteryn_error_codes::emit("oteryn-game-server", &line);
                }
                if !evidence.base {
                    continue;
                }
                let line = Line::new(Level::Warn, "gameplay_transport", "c12_base_damage")
                    .field("session", FieldValue::Token(&session))
                    .field("command", FieldValue::U64(command))
                    .field("target", FieldValue::Token(&target))
                    .field("generation", FieldValue::U64(generation))
                    .field("before", FieldValue::Owned(evidence.before.to_string()))
                    .field("after", FieldValue::Owned(evidence.after.to_string()))
                    .field(
                        "critical",
                        FieldValue::Token(if evidence.critical { "true" } else { "false" }),
                    )
                    .field("element", FieldValue::Token(evidence.element))
                    .field("committed", FieldValue::Owned(committed.to_string()))
                    .field("committed_hits", FieldValue::U64(committed_hits as u64))
                    .field(
                        "augment_bps",
                        FieldValue::U64(u64::from(evidence.augment_bps)),
                    )
                    .field(
                        "armor_blocked",
                        FieldValue::Owned(evidence.armor_blocked.to_string()),
                    );
                oteryn_error_codes::emit("oteryn-game-server", &line);
            }
        }
        if result.applied {
            if let Some(effect) = self.shield_slam_debuff {
                states.arm_shield_slam(runtime, &self.batch, &result, effect);
            }
            if let Some(charms) = &self.outgoing_charms {
                charms.install_fatal_holds(states);
                states.analyser_spell_charms(runtime, &self.batch, &result, &charms.damage);
            }
            if let Some(companion) = self.direct_companion.take() {
                companion
                    .reservation
                    .install_prevalidated(
                        runtime,
                        direct_receipt.expect("prevalidated actual direct COMMIT"),
                    )
                    .expect("same held guards preserve the prevalidated direct slot");
            }
            if let Some(companion) = self.corpse_companion.take() {
                crate::spell::companion_lifecycle::install_reserved_companion(
                    runtime,
                    companion.spawn,
                    &companion.restrictions,
                    companion_receipt.expect("prevalidated actual compound COMMIT"),
                )
                .expect("same held guards retain the prevalidated companion slot");
            }
            if let Some(proof) = self.presentation.take() {
                states
                    .presentations
                    .as_mut()
                    .expect("prevalidated real presentation owner")
                    .install_preflighted(
                        proof,
                        &result,
                        self.magnitude.as_ref().map_or(
                            oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
                            |magnitude| magnitude.analyser_element(),
                        ),
                    );
            }
            if let Some(proof) = self.timers.take() {
                // The same exclusive states borrow retains this exact lane across preflight.
                states
                    .spell_timers
                    .as_mut()
                    .expect("prevalidated actual timer owner")
                    .install_preflighted(proof);
            }
        }
        result
    }
}

/// Proof that [`PreparedNativeCombatCast::check_commit`] passed; only its install consumes it.
#[derive(Debug)]
pub struct CheckedNativeCommit {
    owner: super::CheckedOwnerBatch,
}

fn reject<T>() -> Result<T, SpellCastDisposition> {
    Err(SpellCastDisposition::Rejected)
}

pub use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::{
    is_source_self, may_heal_player,
};

struct PaidOwnerSelf {
    next: PlayerSpellState,
    anchor: crate::foundation::runtime_actor_spell_types::SpellAnchor,
    ability_variant: Option<crate::spell::executable_catalog::DefinitionRef>,
    party_heal: Option<(ExactActorRef, i64)>,
    companion_updates: Vec<(
        crate::foundation::CompanionSnapshot,
        crate::foundation::CompanionState,
    )>,
    companions: Vec<crate::foundation::CompanionSnapshot>,
}
#[allow(clippy::too_many_arguments)]
fn prepare_paid_self(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    owned: &OwnedCastFacts,
    content: &NativeGameplayState,
    before: &PlayerSpellState,
    spell: &SpellDefinition,
    book: &SpellBook,
    operational: &OperationalCastFacts,
    caster: &crate::spell::CasterState,
    party: Option<&super::super::party_spell_owner::SourcePartyWorld>,
    actor_label: &str,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    now: SemanticTimeMicros,
    draw: &mut dyn FnMut(i64, i64) -> i64,
) -> Result<PaidOwnerSelf, SpellCastDisposition> {
    let focus_parameters = match &spell.execution {
        Execution::ActorFocus { profile } => Some(profile.clone()),
        Execution::NativeProfile(p)
            if p.spell()["execution"]["native_behavior"]["key"] == "monk_focus" =>
        {
            Some(p.spell()["execution"]["native_behavior"]["parameters"].clone())
        }
        _ => None,
    };
    if let Some(parameters) = focus_parameters {
        let world = party.ok_or(SpellCastDisposition::Rejected)?;
        let paid = crate::spell::cast::prepare_focus_owner_cast_with_caster(
            before,
            spell,
            book,
            operational,
            caster,
            crate::spell::cast::CastContext {
                caster: actor_label,
                occurrence,
                owner_scope: "channel:source-native-cast",
                now,
                draw,
            },
        )?;
        let party_heal = if let Some(healing) = &paid.plan.healing {
            let selected = oteryn_gameplay_spell_rules::native_actor_states::focus_healing_target(
                &parameters,
                world.caster_facts(),
                world.member_facts(),
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
            let (actor, _) = world
                .actor_for_id(selected)
                .ok_or(SpellCastDisposition::Rejected)?;
            let amount = healing
                .draw_normal(draw)
                .map_err(|_| SpellCastDisposition::Rejected)?;
            Some((actor, amount))
        } else {
            None
        };
        return Ok(PaidOwnerSelf {
            next: paid.next,
            anchor: paid.anchor,
            ability_variant: None,
            party_heal,
            companion_updates: Vec::new(),
            companions: Vec::new(),
        });
    }
    if matches!(&spell.execution,Execution::NativeProfile(p) if p.spell()["execution"]["native_behavior"]["key"]=="companion_haste")
    {
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
            content.source_digest(),
        );
        let decision = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(nonce(
            b"oteryn:native-cast-occurrence:v1",
            owned.binding().actor,
            command.game_session_id(),
            command.command_id().get(),
            &[],
        ));
        // These positive SPEED/ATTRIBUTES profiles do not consume shield capacity or
        // PvE damage re-entry flags; those nominal fields confer no such qualification.
        let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
            now: now.get(),
            base_speed: u16::try_from(before.owned_base_speed())
                .map_err(|_| SpellCastDisposition::Rejected)?,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: decision,
        };
        let paid = crate::spell::companion_execution::prepare_haste_owner_cast_with_caster(
            runtime,
            room.movement_cells(),
            before,
            spell,
            operational,
            caster,
            owned.binding().actor,
            command.game_session_id(),
            super::super::equipment_move::equipment_effects_owner::speed_term(
                owned.equipment(),
                content,
            ),
            &facts,
            draw,
        )?;
        return Ok(PaidOwnerSelf {
            next: paid.next,
            anchor: paid.anchor,
            ability_variant: None,
            party_heal: None,
            companion_updates: paid.companion_updates,
            companions: paid.companions,
        });
    }
    let paid = crate::spell::cast::prepare_source_self_cast_with_caster(
        before,
        spell,
        book,
        operational,
        caster,
        crate::spell::cast::CastContext {
            caster: actor_label,
            owner_scope: "channel-owner",
            occurrence,
            now,
            draw,
        },
    )?;
    Ok(PaidOwnerSelf {
        next: paid.next,
        anchor: paid.anchor,
        ability_variant: paid.ability_variant,
        party_heal: None,
        companion_updates: Vec::new(),
        companions: Vec::new(),
    })
}

/// Ordinary self effects use the same durable source cost, original-attempt ledger,
/// training receipt and whole-player successor as native combat. The pure self helper
/// resolves the actual ConditionStore/health/Harmony on a clone, never the live actor.
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
async fn prepare_source_self_from_owners(
    reads: &mut CastReads<'_, '_>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    rune: Option<&ItemSpellCastIntent>,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    if !is_source_self(spell)
        || intent.target != SpellTarget::None
        || intent.aim_at_target
        || book.indexed(intent.spell) != Some(spell)
        || content.spell_book().indexed(intent.spell) != Some(spell)
        || !matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
    {
        return reject();
    }
    let b = owned.binding();
    let actual = runtime.binding();
    if b.session != command.game_session_id()
        || authority.command() != command
        || authority.character_id_bytes() != b.character
        || authority.compatible_content_digest() != content.source_digest()
        || authority.runtime_scope() != actual.runtime_scope()
        || authority.scope_generation() != actual.scope_generation().get()
        || b.content_digest != runtime.content_pin().server_artifact_digest()
    {
        return reject();
    }
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let party = if may_heal_player(spell)
        || matches!(
            before.source_party_vocation(),
            crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
        ) {
        Some(
            super::super::party_spell_owner::cast_party_world(
                reads, root, authority, runtime, states, b.actor, b.session,
            )
            .await
            .map_err(|_| SpellCastDisposition::Rejected)?,
        )
    } else {
        None
    };
    let caster = owned
        .caster(
            &before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let current = runtime
        .read_actor_position(b.actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let position = tile(current.position());
    let flags = cast_tile(reads, authority, room, runtime, objects, position).await?;
    if !flags.present {
        return reject();
    }
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE source_self_prepare stage=tile_qualified");
    let operational = OperationalCastFacts {
        caster_position: position,
        target_position: None,
        target: None,
        line_of_sight_clear: None,
        direction_available: current.facing().is_some(),
        wheel_unlocked: None,
        in_protection_zone: flags.protection,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let actor_label = format!("actor:{}", super::hex(&b.actor.placement_identity()));
    let profile = spell
        .authored
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    let mut requests = Vec::new();
    let mut append = |binding: &str| {
        requests.push(super::super::spell_presentations::LocatedCueRequest {
            binding: binding.into(),
            target: super::super::spell_presentations::CueTarget::Actor(b.actor),
        })
    };
    if let Some(p) = &profile.header.presentation {
        for binding in p.cast_cue.iter().chain(p.impact_cue.iter()) {
            append(binding);
        }
    }
    for effect in &profile.dependencies.effects {
        if let Some(p) = &effect.presentation {
            for binding in p
                .impact_asset_binding
                .iter()
                .chain(p.caster_effect_asset_binding.iter())
            {
                append(binding);
            }
            // A projectile to self has no qualified projectile target path.
            if p.projectile_asset_binding.is_some() {
                return reject();
            }
        }
    }
    if let Execution::NativeProfile(p) = &spell.execution {
        if p.spell()["execution"]["native_behavior"]["key"] == "companion_haste"
            && p.spell()["execution"]["native_behavior"]["parameters"]["caster_effect"]
                == "magic_green"
        {
            append(crate::spell::spell_presentations::SOURCE_MAGIC_GREEN_CUE);
        }
        if let Some(effect) = p.spell()["execution"]["native_behavior"]["parameters"]
            ["presentation"]["effect_asset_binding"]
            .as_str()
        {
            append(effect);
        }
    }
    let roster = cast_roster(runtime, b.actor)?;
    let attacker = CharacterId::decode(&b.character).map_err(|_| SpellCastDisposition::Rejected)?;
    let formula = content
        .training_formula()
        .ok_or(SpellCastDisposition::Rejected)?;
    let make_batch = |paid: &PaidOwnerSelf| -> Result<OwnerCombatBatch, SpellCastDisposition> {
        let mut effects=paid.companion_updates.iter().enumerate().map(|(ordinal,(expected,next))|
            Ok(crate::foundation::runtime_actor_spell_types::OwnerCombatEffect {target:expected.actor,
                sub_ordinal:u16::try_from(ordinal).map_err(|_|SpellCastDisposition::Rejected)?,
                change:crate::foundation::runtime_actor_spell_types::OwnerCombatChange::CompanionConditions(Box::new(
                    crate::foundation::runtime_actor_spell_types::CompanionConditionUpdate {expected:expected.clone(),next:next.clone()}))
            })).collect::<Result<Vec<_>,SpellCastDisposition>>()?;
        if let Some((actor, magnitude)) = paid.party_heal {
            if actor != b.actor {
                effects.push(
                    crate::foundation::runtime_actor_spell_types::OwnerCombatEffect {
                        target: b.actor,
                        sub_ordinal: u16::try_from(effects.len())
                            .map_err(|_| SpellCastDisposition::Rejected)?,
                        change:
                            crate::foundation::runtime_actor_spell_types::OwnerCombatChange::Heal {
                                target_atom: crate::spell::combat_execution::actor_atom(b.actor),
                                magnitude,
                            },
                    },
                );
            }
            effects.push(
                crate::foundation::runtime_actor_spell_types::OwnerCombatEffect {
                    target: actor,
                    sub_ordinal: u16::try_from(effects.len())
                        .map_err(|_| SpellCastDisposition::Rejected)?,
                    change: crate::foundation::runtime_actor_spell_types::OwnerCombatChange::Heal {
                        target_atom: crate::spell::combat_execution::actor_atom(actor),
                        magnitude,
                    },
                },
            );
        }
        Ok(OwnerCombatBatch { caster:b.actor,attacker,current_lease_generation:b.lease_generation,command,
            occurrence:occurrence.clone().into(),anchor:Some(paid.anchor.clone()),now_us:Some(now),now_ms:now.get()/1_000,
            effects,deferred:None,binding:serde_json::to_vec(&json!({"intent":source_cast_intent(intent,rune),
                "source_definition":format!("{profile:?}"),"capture_format":"owner-debug-r21",
                "equipment_facts":format!("{:?}",owned.equipment()),"character_revision":b.character_revision,
                "paid_successor":format!("{:?}",paid.next),"selected_variant":format!("{:?}",paid.ability_variant),
                "source_party":party.as_ref().map(|p|format!("{:?}",p.source()))})).map_err(|_|SpellCastDisposition::Rejected)? })
    };
    let mut preview = prepare_paid_self(
        runtime,
        room,
        owned,
        content,
        &before,
        spell,
        book,
        &operational,
        &caster,
        party.as_ref(),
        &actor_label,
        command,
        occurrence.clone(),
        now,
        &mut |minimum, _| minimum,
    )?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE source_self_prepare stage=paid_preview");
    item_spell_augments::cooldown(owned, spell, &mut preview.next, &mut preview.anchor, now)?;
    // Source reentry protection suppresses outgoing ally healing; self healing
    // remains eligible. This selection preview consumes no live random stream.
    if preview
        .party_heal
        .is_some_and(|(target, _)| target != b.actor)
        && runtime
            .current_player_reentry_protection(b.actor, b.session, now.get())
            .map_err(|_| SpellCastDisposition::Rejected)?
    {
        return reject();
    }
    let mut preview_batch = make_batch(&preview)?;
    let mut preview_requests = requests.clone();
    if let Some((actor, _)) = preview.party_heal {
        if actor != b.actor {
            preview_requests.push(super::super::spell_presentations::LocatedCueRequest {
                binding: "appearance:effect/magic_blue".into(),
                target: super::super::spell_presentations::CueTarget::Actor(b.actor),
            });
        }
        // Canary harmonyHeal impact magic-blue is separate from the Focus cast effect.
        preview_requests.push(super::super::spell_presentations::LocatedCueRequest {
            binding: "appearance:effect/magic_blue".into(),
            target: super::super::spell_presentations::CueTarget::Actor(actor),
        });
    }
    states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(
            runtime,
            content,
            intent.spell,
            spell,
            &mut preview_batch,
            preview_requests,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE source_self_prepare stage=presentation_preview");
    runtime
        .stage_spell_batch(&preview_batch)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE source_self_prepare stage=runtime_preview");
    stage_player_batch(runtime, states, &preview_batch, Some(preview.next.clone()))
        .map_err(|_| SpellCastDisposition::Rejected)?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE source_self_prepare stage=player_preview");
    before
        .prepare_paid_training(
            &preview.next,
            &preview.anchor,
            formula,
            training_occurrence,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE source_self_prepare stage=preview_training_qualified");
    let mut paid = prepare_paid_self(
        runtime,
        room,
        owned,
        content,
        &before,
        spell,
        book,
        &operational,
        &caster,
        party.as_ref(),
        &actor_label,
        command,
        occurrence.clone(),
        now,
        draw,
    )?;
    item_spell_augments::cooldown(owned, spell, &mut paid.next, &mut paid.anchor, now)?;
    let mut selected_cues = BTreeSet::new();
    if let Some(p) = &profile.header.presentation {
        selected_cues.extend(
            p.cast_cue
                .iter()
                .chain(p.impact_cue.iter())
                .map(String::as_str),
        );
    }
    let ability = match &paid.ability_variant {
        Some(reference) => Some(
            profile
                .dependencies
                .abilities
                .iter()
                .find(|a| {
                    reference.family == "Ability"
                        && a.identity.key == reference.key
                        && a.identity.revision == reference.revision
                })
                .ok_or(SpellCastDisposition::Rejected)?,
        ),
        None => profile.ability.as_ref(),
    };
    if matches!(spell.execution, Execution::AbilityVariants(_)) && paid.ability_variant.is_none() {
        return reject();
    }
    if let Some(ability) = ability {
        for reference in &ability.effects {
            let effect = profile
                .dependencies
                .effects
                .iter()
                .find(|e| {
                    reference.family == "Effect"
                        && e.identity.key == reference.key
                        && e.identity.revision == reference.revision
                })
                .ok_or(SpellCastDisposition::Rejected)?;
            if let Some(p) = &effect.presentation {
                selected_cues.extend(
                    p.impact_asset_binding
                        .iter()
                        .chain(p.caster_effect_asset_binding.iter())
                        .map(String::as_str),
                );
            }
        }
    }
    if let Execution::NativeProfile(p) = &spell.execution {
        if p.spell()["execution"]["native_behavior"]["key"] == "companion_haste"
            && p.spell()["execution"]["native_behavior"]["parameters"]["caster_effect"]
                == "magic_green"
        {
            selected_cues.insert(crate::spell::spell_presentations::SOURCE_MAGIC_GREEN_CUE);
        }
        if let Some(effect) = p.spell()["execution"]["native_behavior"]["parameters"]
            ["presentation"]["effect_asset_binding"]
            .as_str()
        {
            selected_cues.insert(effect);
        }
    }
    // Keep the originally selected Ability reference. Preflight above covers every possible
    // source cue before RNG, but the committed queue contains only the resolved branch.
    requests.retain(|request| selected_cues.contains(request.binding.as_str()));
    if let Some((actor, _)) = paid.party_heal {
        if actor != b.actor {
            requests.push(super::super::spell_presentations::LocatedCueRequest {
                binding: "appearance:effect/magic_blue".into(),
                target: super::super::spell_presentations::CueTarget::Actor(b.actor),
            });
        }
        requests.push(super::super::spell_presentations::LocatedCueRequest {
            binding: "appearance:effect/magic_blue".into(),
            target: super::super::spell_presentations::CueTarget::Actor(actor),
        });
    }
    let mut batch = make_batch(&paid)?;
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(runtime, content, intent.spell, spell, &mut batch, requests)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let training = before
        .prepare_paid_training(
            &paid.next,
            &paid.anchor,
            formula,
            training_occurrence,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let player_predecessors = party
        .as_ref()
        .map_or_else(Vec::new, |p| p.player_predecessors());
    Ok(PreparedNativeCombatCast {
        shield_slam_debuff: None,
        outgoing_charms: None,
        leech_inputs: Vec::new(),
        item_spell_leech: (0, 0),
        corpse_companion: None,
        direct_companion: None,
        field_policy_revision: None,
        carried_target: None,
        item_operations: Vec::new(),
        item_creations: Vec::new(),
        party,
        before,
        paid: paid.next,
        batch,
        tile_facts: BTreeMap::from([(position, flags)]),
        roster,
        training,
        timers: None,
        magnitude: None,
        facts_binding: b.clone(),
        creatures: paid.companions,
        players: player_predecessors,
        equipment: owned.equipment().clone(),
        presentation: Some(presentation),
        installation: None,
    })
}
fn cell(p: TilePosition) -> MovementLocalPosition {
    MovementLocalPosition {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}
fn tile(p: MovementLocalPosition) -> TilePosition {
    TilePosition {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}
fn offset(p: TilePosition, dx: i32, dy: i32) -> Result<TilePosition, SpellCastDisposition> {
    cast_plans::offset(plan_position(p), dx, dy)
        .map(cast_position)
        .map_err(|_| SpellCastDisposition::Rejected)
}
fn direction(facing: MovementFacing) -> Direction {
    match facing {
        MovementFacing::North => Direction::North,
        MovementFacing::East => Direction::East,
        MovementFacing::South => Direction::South,
        MovementFacing::West => Direction::West,
    }
}
fn delta(d: Direction) -> (i32, i32) {
    match d {
        Direction::North => (0, -1),
        Direction::East => (1, 0),
        Direction::South => (0, 1),
        Direction::West => (-1, 0),
        Direction::NorthWest => (-1, -1),
        Direction::NorthEast => (1, -1),
        Direction::SouthEast => (1, 1),
        Direction::SouthWest => (-1, 1),
    }
}
fn source_intent(intent: &SpellCastIntent) -> Value {
    json!({"index":intent.spell.get(),
    "target":match intent.target {SpellTarget::None=>json!(["none"]),
        SpellTarget::AttackTarget=>json!(["attack"]),SpellTarget::SelfOrigin=>json!(["self_origin"]),SpellTarget::Position(p)=>json!(["position",p.x,p.y,p.floor])},
    "aim":intent.aim_at_target})
}

fn source_cast_intent(intent: &SpellCastIntent, rune: Option<&ItemSpellCastIntent>) -> Value {
    let mut source = source_intent(intent);
    if let Some(rune) = rune {
        source["rune"] = json!({"instance":rune.rune_item_instance,
            "expected_state_revision":rune.expected_state_revision});
        if let Some(target) = rune.target_item {
            source["target_item"] = json!({"instance":target.item_instance,"expected_state_revision":target.expected_state_revision});
        }
    }
    source
}

fn source_parameter_intent(
    intent: &SpellCastIntent,
    parameter: &ParameterSpellCastIntent,
) -> Result<Value, SpellCastDisposition> {
    if parameter.intent != *intent || intent.target != SpellTarget::None || intent.aim_at_target {
        return reject();
    }
    let mut value = source_intent(intent);
    value["parameter_v2_bytes"] = json!(
        encode_parameter_spell_cast_intent(parameter)
            .map_err(|_| SpellCastDisposition::Rejected)?
    );
    Ok(value)
}
fn source_original_intent(
    intent: &SpellCastIntent,
    rune: Option<&ItemSpellCastIntent>,
    parameter: Option<&ParameterSpellCastIntent>,
) -> Result<Value, SpellCastDisposition> {
    match parameter {
        Some(p) if rune.is_none() => source_parameter_intent(intent, p),
        Some(_) => reject(),
        None => Ok(source_cast_intent(intent, rune)),
    }
}
/// Exact retained original input resolves before clock/current-target/cost reads or RNG.
/// A retry whose spell/target/aim changed cannot reuse another command's receipt.
pub fn replay(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    caster: ExactActorRef,
    character: CharacterId,
    lease: u64,
    command: CommandRef,
    intent: &SpellCastIntent,
) -> Result<Option<CombatBatchReceipt>, Error> {
    replay_with_rune(
        runtime, states, caster, character, lease, command, intent, None, None, None, &mut None,
    )
}
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
pub(in crate::gameplay_transport) fn replay_with_rune(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    caster: ExactActorRef,
    character: CharacterId,
    lease: u64,
    command: CommandRef,
    intent: &SpellCastIntent,
    rune: Option<&ItemSpellCastIntent>,
    legacy: Option<&LegacyRuneUse>,
    parameter: Option<&ParameterSpellCastIntent>,
    parameter_output: &mut Option<ParameterSpellCastResult>,
) -> Result<Option<CombatBatchReceipt>, Error> {
    let Some(batch) = runtime.retained_spell_batch(caster, character, lease, command)? else {
        return Ok(None);
    };
    let saved: Value = serde_json::from_slice(&batch.binding).map_err(|_| Error::InvalidBatch)?;
    let legacy_binding = legacy
        .map(LegacyRuneUse::binding)
        .transpose()
        .map_err(|_| Error::CommandConflict)?;
    if saved["legacy_rune_use"]
        != legacy_binding
            .map(|bytes| json!(bytes))
            .unwrap_or(Value::Null)
        || saved["intent"]
            != source_original_intent(intent, rune, parameter)
                .map_err(|_| Error::CommandConflict)?
    {
        return Err(Error::CommandConflict);
    }
    let private_result = if parameter.is_some() {
        let bytes: Vec<u8> = serde_json::from_value(saved["parameter_result"].clone())
            .map_err(|_| Error::InvalidBatch)?;
        Some(decode_parameter_spell_cast_result(&bytes).map_err(|_| Error::InvalidBatch)?)
    } else {
        None
    };
    let staged = runtime.stage_spell_batch(&batch)?;
    if staged.will_apply() {
        return Err(Error::InvalidBatch);
    }
    let receipt = commit_owner_batch(runtime, states, staged, None)?;
    *parameter_output = private_result;
    Ok(Some(receipt))
}

pub use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
/// Only this constructor reads the flags: source tile metadata plus locked actual Item rows.
/// A refusal stands only on a transaction that still answers. The reads fold a failed statement
/// into `Rejected`; when the pass deadline (`transaction_timeout`) or a lost connection ended the
/// statement, PostgreSQL refuses every later one, and the cast stays pending for a new pass.
pub(in crate::gameplay_transport) async fn refusal_on_live_transaction(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<(), crate::durability::DurabilityError> {
    sqlx::query("SELECT 1")
        .execute(&mut **tx)
        .await
        .map(|_| ())
        .map_err(|_| crate::durability::DurabilityError::Unavailable)
}

/// Qualify the caster tile before reading effect geometry or recipe-specific owners.
#[allow(clippy::too_many_arguments)]
async fn qualify_aggressive_cast_origin(
    reads: &mut CastReads<'_, '_>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    actor: ExactActorRef,
    before: &PlayerSpellState,
    spell: &SpellDefinition,
    now: SemanticTimeMicros,
    refusal_detail: &mut Option<oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail>,
) -> Result<Option<TileFlags>, SpellCastDisposition> {
    if !spell.aggressive || !matches!(spell.carrier, crate::spell::Carrier::Instant { .. }) {
        return Ok(None);
    }
    let current = runtime
        .read_actor_position(actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let flags = cast_tile(
        reads,
        authority,
        room,
        runtime,
        objects,
        tile(current.position()),
    )
    .await?;
    if flags.present && flags.protection {
        crate::spell::cast::admit_cast_in_protection_zone(before, spell, now).map_err(
            |refusal| {
                *refusal_detail = refusal.detail;
                refusal.disposition
            },
        )?;
    }
    // The caller holds the same owner guards through geometry preparation.
    Ok(Some(flags))
}

pub(in crate::gameplay_transport) async fn read_tile(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    position: TilePosition,
) -> Result<TileFlags, SpellCastDisposition> {
    read_projectile_tile(tx, authority, room, runtime, objects, position)
        .await
        .map_err(|_| SpellCastDisposition::Rejected)?
        .map(|(flags, _)| flags)
        .ok_or(SpellCastDisposition::Rejected)
}

/// A position the map does not hold.
pub(in crate::gameplay_transport) const OUTSIDE_MAP: TileFlags = TileFlags {
    projectile: false,
    solid: false,
    floor_change: false,
    protection: false,
    present: false,
};

/// A missing geometry fact is a local obstruction for a splash, while an
/// invalid authority, scope, or SQL read must still abort the shot.
pub(in crate::gameplay_transport) async fn read_projectile_tile(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    position: TilePosition,
) -> Result<Option<(TileFlags, bool)>, SpellCastDisposition> {
    use crate::spell::world_execution::WorldRelocationError;

    let cells = room.movement_cells();
    let logical = crate::content::LogicalCell {
        x: position.x,
        y: position.y,
        z: i32::from(position.floor),
    };
    match cells.spell_tiles().lookup(cells.scope(), logical) {
        Err(SpellTileLookupError::Absent) => {
            return Ok(Some((OUTSIDE_MAP, false)));
        }
        Err(SpellTileLookupError::ScopeMismatch) => return reject(),
        // Mutable source placements require same-transaction initialization receipts.
        Err(SpellTileLookupError::Unknown) | Ok(_) => {}
    }
    let served = authority.served_tile(runtime, cell(position));
    #[cfg(test)]
    if authority.serves_tiles() {
        super::super::rune_use_bridge::test_faults::count_tile_read(served.is_some());
    }
    if let Some(facts) = served {
        return Ok(facts.map(tile_flags));
    }
    if authority.note_missing_tile(cell(position)) {
        return reject();
    }
    #[cfg(test)]
    if authority.serves_tiles() {
        super::super::rune_use_bridge::test_faults::count_guarded_tile_sql();
    }
    let static_tile = match crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx,
        authority,
        room,
        runtime,
        objects,
        cell(position),
    )
    .await
    {
        Ok(tile) => tile,
        Err(
            WorldRelocationError::MissingTileMetadata
            | WorldRelocationError::MissingDynamicProjectileFlags,
        ) => {
            authority.keep_tile(cell(position), None);
            return Ok(None);
        }
        Err(_) => return reject(),
    };
    let target = SpellGroundTarget::for_native_tile_read(room, runtime, cell(position))
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let actual = read_spell_tile_in_transaction(tx, authority, &target)
        .await
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let facts = CombatTileFacts::join(static_tile.qualified_tile(), &actual);
    authority.keep_tile(cell(position), Some(facts));
    Ok(Some(tile_flags(facts)))
}

/// The flags of a tile, and whether its static map fact alone blocks.
pub(in crate::gameplay_transport) fn tile_flags(facts: CombatTileFacts) -> (TileFlags, bool) {
    (
        TileFlags {
            projectile: facts.blocks_projectile,
            solid: facts.blocks_movement,
            floor_change: facts.floor_change,
            protection: facts.protection_zone,
            present: facts.ground_present,
        },
        facts.immovable_block_solid,
    )
}

/// What a cast reads before the guarded span.
#[derive(Default)]
pub(in crate::gameplay_transport) struct PlannedReads {
    pub(in crate::gameplay_transport) tiles: BTreeSet<TilePosition>,
    /// The PvP rule is asked about the players on these tiles.
    pub(in crate::gameplay_transport) players_on: BTreeSet<TilePosition>,
}

/// ARCH-SPELL-LOCK-2 §1.5: the tiles to read before the guarded span: those of the attempt this
/// pass resumes, else those a preparation would read now, and always the caster's own. A cast
/// whose plan is refused or belongs to another owner reads the rest in place.
#[allow(clippy::too_many_arguments)]
fn plan_reads(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    named: bool,
    actor: ExactActorRef,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    now: SemanticTimeMicros,
    pending: Option<&PendingNativeCast>,
) -> PlannedReads {
    let mut planned = if let Some(attempt) = pending {
        PlannedReads {
            tiles: attempt.prepared.tile_facts.keys().copied().collect(),
            ..PlannedReads::default()
        }
    } else if named
        || native_companion_item_cast::direct_applicable(spell)
        || native_world_item_cast::applicable(spell)
        || is_source_self(spell)
    {
        PlannedReads::default()
    } else if ordinary_combat::applicable(spell) {
        ordinary_combat::planned_reads(runtime, states, spell, intent, actor, attack_target, now)
            .unwrap_or_default()
    } else {
        PlannedReads {
            tiles: preparation::planned_tiles(
                runtime,
                states,
                spell,
                intent,
                actor,
                attack_target,
                now,
            )
            .unwrap_or_default(),
            ..PlannedReads::default()
        }
    };
    if pending.is_none()
        && let Ok(roster) = cast_roster(runtime, actor)
    {
        let carnage = outgoing_charms::carnage_tiles(runtime, states, actor, &roster, |at| {
            planned.tiles.contains(at)
        });
        planned.tiles.extend(carnage);
    }
    if let Ok(caster) = runtime.read_actor_position(actor) {
        planned.tiles.insert(tile(caster.position()));
    }
    planned
}

/// Whether the World's field policy is still the one the cast's fields were chosen under. A
/// failed read is an error: the caller may write nothing more on that transaction.
async fn field_policy_is_current(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    expected: Option<&str>,
) -> Result<bool, DurabilityError> {
    let Some(expected) = expected else {
        return Ok(true);
    };
    Ok(
        crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
            tx,
            root,
            authority.runtime_scope(),
            authority.scope_generation(),
        )
        .await?
        .is_some_and(|current| current.bind(&*tx).revision() == expected),
    )
}

/// How often a cast may release its Channel guards for a read the guarded span misses. After
/// that the span reads the rest in place, so a cast in a moving crowd still ends.
const SPAN_REREADS: u8 = 2;

/// ARCH-SPELL-LOCK-2 §1.5: what one round of the guarded span needs from the database. It is
/// planned under the Channel guards and read without them.
struct SpanReads {
    tiles: Option<(PreparedProjectileMap, BTreeSet<TilePosition>)>,
    players: Vec<super::super::pvp_live::PreparedPvpTarget>,
    /// The other players of the Channel, for a cast that asks for the caster's party.
    party: Option<Vec<(CurrentPartyPresence, [u8; 16])>>,
    taints: Option<CurrentVisibleActorObservation>,
}

/// The cast a [`SpanReads`] is planned for.
struct SpanCast<'a> {
    active: &'a crate::content::ActiveGeneration,
    room: &'a QualifiedNativeEntryRoom,
    spell: &'a SpellDefinition,
    actor: ExactActorRef,
    session: GameSessionId,
}

impl SpanCast<'_> {
    fn plan(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &LocalObjectRuntime,
        planned: PlannedReads,
        pending: Option<&PendingNativeCast>,
    ) -> SpanReads {
        let (actor, session) = (self.actor, self.session);
        let players = super::super::pvp_live::PvpPairReads::plan(
            runtime,
            states,
            self.room,
            objects,
            (actor, session),
            |position| planned.players_on.contains(&tile(position)),
        );
        let party = self
            .asks_for_party(runtime, states, pending)
            .then(|| self.present_players(runtime, states));
        SpanReads {
            tiles: PreparedProjectileMap::new(self.room, runtime, objects)
                .ok()
                .map(|map| (map, planned.tiles)),
            players,
            party,
            taints: if pending.is_none() {
                super::super::soul_war_callbacks::plan_command_source(
                    self.active,
                    self.room,
                    runtime,
                    actor,
                    session,
                )
            } else {
                None
            },
        }
    }

    fn asks_for_party(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        pending: Option<&PendingNativeCast>,
    ) -> bool {
        if let Some(attempt) = pending {
            return attempt.prepared.party.is_some();
        }
        matches!(self.spell.execution, Execution::PartyBuff(_))
            || may_heal_player(self.spell)
            || states
                .get(runtime, self.actor, self.session)
                .is_some_and(|state| {
                    matches!(
                        state.source_party_vocation(),
                        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
                    )
                })
    }

    fn present_players(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> Vec<(CurrentPartyPresence, [u8; 16])> {
        states
            .actors
            .iter()
            .filter(|(actor, _, _)| *actor != self.actor)
            .filter_map(|(actor, session, _)| {
                let lease = runtime.bound_attacker_lease(*actor, *session).ok()?;
                let presence = CurrentPartyPresence::qualify(runtime, *actor, *session)?;
                Some((presence, *lease.character_id().as_bytes()))
            })
            .collect()
    }
}

/// A refused read leaves its fact to the guarded span; a failed statement ends the transaction.
fn unless_failed(result: Result<(), SpellItemError>) -> Result<(), DurabilityError> {
    match result {
        Err(
            SpellItemError::Database(_) | SpellItemError::Durability(DurabilityError::Database(_)),
        ) => Err(DurabilityError::Unavailable),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// Canary 99902524 map.cpp 845–949: endpoint-exclusive u16 Wu accumulator.
/// The third tuple member is the source last-diagonal-step obstruction exemption.
pub(in crate::gameplay_transport) fn sight_steps(
    a: TilePosition,
    b: TilePosition,
) -> Result<Vec<(TilePosition, bool)>, SpellCastDisposition> {
    crate::spell::world_execution::source_sight_steps(cell(a), cell(b))
        .map(|steps| {
            steps
                .into_iter()
                .map(|(p, near)| {
                    (
                        TilePosition {
                            x: p.x,
                            y: p.y,
                            floor: p.floor,
                        },
                        near,
                    )
                })
                .collect()
        })
        .map_err(|_| SpellCastDisposition::Rejected)
}

/// Geometry is read from the already closed native recipe, independent of tile permission.
fn area_candidates(
    parameters: &Value,
    origin: TilePosition,
    d: Direction,
) -> Result<BTreeSet<TilePosition>, SpellCastDisposition> {
    cast_plans::area_candidates(parameters, plan_position(origin), delta(d))
        .map(|tiles| tiles.into_iter().map(cast_position).collect())
        .map_err(|_| SpellCastDisposition::Rejected)
}

#[path = "native_combat_cast/delayed_strikes.rs"]
pub(in crate::gameplay_transport) mod delayed_strikes;
#[path = "native_combat_cast/empowerment.rs"]
mod empowerment;
/// All facts originate in the actual owner, static qualified content and the same SQL Item
/// transaction. Missing Premium/learning/Wheel/elemental/magnitude is refused before RNG.
#[path = "native_combat_cast/monk_equipment.rs"]
mod monk_equipment;
#[path = "native_combat_cast/prepare.rs"]
mod preparation;
pub use preparation::prepare_from_owners;
pub(in crate::gameplay_transport) use preparation::prepare_strike_due;

fn presentation_requests(
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    plan: &NativeCombatPlan,
    profile: &crate::spell::native::CompiledNativeSpell,
    actors: &[LiveActorBinding],
    caster: ExactActorRef,
    monk_impact: Option<&str>,
) -> Result<Vec<super::super::spell_presentations::LocatedCueRequest>, SpellCastDisposition> {
    use super::super::spell_presentations::{CueTarget, LocatedCueRequest, QualifiedCueTile};
    let mut result = Vec::new();
    let spell = profile.spell();
    let cast_cue = || {
        spell["presentation"]["cast_cue"]
            .as_str()
            .map(|binding| LocatedCueRequest {
                binding: binding.to_owned(),
                target: CueTarget::Actor(caster),
            })
    };
    let effect = monk_impact.or_else(|| {
        if matches!(
            spell["identity"]["key"].as_str(),
            Some(monk_equipment::SHIELD_BASH | monk_equipment::SHIELD_SLAM)
        ) {
            return Some(crate::gameplay_transport::spell_presentations::SHIELD_ATTACK_IMPACT);
        }
        spell["execution"]["native_behavior"]["parameters"]["effect_asset_binding"].as_str()
    });
    let Some(effect) = effect else {
        // Divine Empowerment shows its field items and uses the authored cast cue.
        return if spell["execution"]["native_behavior"]["key"] == "owned_field_buff" {
            Ok(cast_cue().into_iter().collect())
        } else {
            reject()
        };
    };
    let actor = |id| {
        actors
            .iter()
            .find(|a| a.source_id == id)
            .map(|a| a.actor)
            .ok_or(SpellCastDisposition::Rejected)
    };
    let mut tiles = BTreeSet::new();
    let mut direct = Vec::new();
    match plan {
        NativeCombatPlan::Combat(p) => match &p.area {
            Some(area) => {
                tiles.extend(area.central_tiles.iter().copied());
                tiles.extend(area.side_tiles.iter().copied());
            }
            None => {
                for hit in &p.hits {
                    if hit.delay_ms == 0 {
                        direct.push(actor(hit.target)?);
                    }
                }
            }
        },
        NativeCombatPlan::MassSpiritMend { area, .. } => {
            tiles.extend(area.central_tiles.iter().copied());
        }
        NativeCombatPlan::MonsterAi { overrides, .. } => {
            for target in overrides {
                if target.delay_ms == 0 {
                    direct.push(actor(target.target)?);
                }
            }
        }
        NativeCombatPlan::Avatar(_) | NativeCombatPlan::ManaShield { .. } => direct.push(caster),
    }
    for target in direct {
        result.push(LocatedCueRequest {
            binding: effect.to_owned(),
            target: CueTarget::Actor(target),
        });
    }
    for position in tiles {
        result.push(LocatedCueRequest {
            binding: effect.to_owned(),
            target: CueTarget::Tile(
                QualifiedCueTile::from_owners(room, runtime, cell(position))
                    .map_err(|_| SpellCastDisposition::Rejected)?,
            ),
        });
    }
    result.extend(cast_cue());
    Ok(result)
}

fn timer_requests(
    lowered: &crate::spell::combat_batch::LoweredNativeCombat,
    profile: &crate::spell::native::CompiledNativeSpell,
    occurrence: &AbilityOccurrence,
    position: TilePosition,
    now: SemanticTimeMicros,
) -> Result<Vec<ScheduleRequest>, SpellCastDisposition> {
    let mut requests = Vec::new();
    for deferred in &lowered.delayed {
        let due = now
            .get()
            .checked_add(
                deferred
                    .delay_ms
                    .checked_mul(1000)
                    .ok_or(SpellCastDisposition::Rejected)?,
            )
            .ok_or(SpellCastDisposition::Rejected)?;
        requests.push(ScheduleRequest {
            occurrence: SpellTimerOccurrence {
                command: lowered.batch.command,
                phase: deferred.effect.sub_ordinal,
            },
            due: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(due),
            payload: TimerPayload::NativeOwnerEffect(SavedNativeOwnerEffect {
                binding: CastBinding {
                    spell: profile.clone(),
                    caster: lowered.batch.caster,
                    attacker: lowered.batch.attacker,
                    command: lowered.batch.command,
                    occurrence: occurrence.clone(),
                    parent_binding: lowered.batch.binding.clone(),
                    cast_at: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        now.get(),
                    ),
                    cast_position: position,
                    cast_snapshot: None,
                },
                effect: deferred.effect.clone(),
            }),
        });
    }
    Ok(requests)
}
fn timer_preflight(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    requests: Vec<ScheduleRequest>,
    stamp: crate::foundation::RuntimeWorkStamp,
) -> Result<ValidatedTimerInstall, SpellCastDisposition> {
    let owner = states
        .spell_timers
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    let fence = runtime
        .owner_fence()
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let reservation = owner
        .schedule_reservation(fence, stamp, requests)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    owner
        .preflight_install(fence, stamp, batch, reservation)
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub(in crate::gameplay_transport) fn cast_occurrence_id(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("native-cast:{hex}")
}

pub(in crate::gameplay_transport) fn cast_occurrence_bytes(
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
) -> [u8; 16] {
    nonce(
        b"oteryn:native-cast-occurrence:v1",
        actor,
        session,
        command,
        &[],
    )
}

fn nonce(
    tag: &[u8],
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
    extra: &[u8],
) -> [u8; 16] {
    use sha2::{Digest, Sha256};
    let hash = Sha256::new()
        .chain_update(tag)
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(command.to_be_bytes())
        .chain_update(extra)
        .finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash[..16]);
    bytes[6] = (bytes[6] & 15) | 0x70;
    bytes[8] = (bytes[8] & 63) | 0x80;
    bytes
}
#[allow(clippy::too_many_arguments)]
async fn prepare_named_failure(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: &OwnedCastFacts,
    spell: &SpellDefinition,
    parameter: &ParameterSpellCastIntent,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    reason: &str,
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    let actor = owned.binding().actor;
    let session = command.game_session_id();
    if !super::parameter_cast::named_player_spell(spell)
        || owned.binding().session != session
        || authority.command() != command
        || authority.character_id_bytes() != owned.binding().character
    {
        return reject();
    }
    let before = states
        .get(runtime, actor, session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let caster = owned
        .caster(
            &before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let paid = crate::spell::cast::prepare_named_player_failure_owner_cast_with_caster(
        &before, spell, now, &caster,
    )?;
    let position = runtime
        .read_actor_position(actor)
        .map_err(|_| SpellCastDisposition::Rejected)?
        .position();
    let origin = TilePosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    };
    let tile = read_tile(tx, authority, room, runtime, objects, origin).await?;
    let feedback = super::parameter_cast::source_feedback(reason, Some("poff"))?;
    let result = ParameterSpellCastResult {
        disposition: SpellCastDisposition::Rejected,
        feedback,
        editor: None,
    };
    let result_bytes =
        encode_parameter_spell_cast_result(&result).map_err(|_| SpellCastDisposition::Rejected)?;
    let training = before
        .prepare_paid_training(
            &paid.next,
            &paid.anchor,
            content
                .training_formula()
                .ok_or(SpellCastDisposition::NotAvailable)?,
            training_occurrence,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let batch=OwnerCombatBatch{caster:actor,attacker:CharacterId::decode(&owned.binding().character).map_err(|_|SpellCastDisposition::Rejected)?,
        current_lease_generation:owned.binding().lease_generation,command,occurrence:occurrence.into(),anchor:Some(paid.anchor),
        now_us: Some(now),
        now_ms:now.get()/1000,effects:Vec::new(),deferred:None,
        binding:serde_json::to_vec(&json!({"intent":source_parameter_intent(&parameter.intent,parameter)?,"parameter_result":result_bytes,
            "spell":format!("{spell:?}"),"before":format!("{before:?}"),"paid":format!("{:?}",paid.next),"owned":format!("{owned:?}")})).map_err(|_|SpellCastDisposition::Rejected)?};
    let roster = cast_roster(runtime, actor)?;
    Ok(PreparedNativeCombatCast {
        shield_slam_debuff: None,
        outgoing_charms: None,
        leech_inputs: Vec::new(),
        item_spell_leech: (0, 0),
        corpse_companion: None,
        direct_companion: None,
        field_policy_revision: None,
        carried_target: None,
        item_operations: Vec::new(),
        item_creations: Vec::new(),
        party: None,
        before: before.clone(),
        paid: paid.next,
        batch,
        tile_facts: BTreeMap::from([(origin, tile)]),
        roster,
        training,
        timers: None,
        magnitude: None,
        facts_binding: owned.binding().clone(),
        creatures: Vec::new(),
        players: vec![(actor, session, before)],
        equipment: owned.equipment().clone(),
        presentation: None,
        installation: None,
    })
}

fn source_cost_request(
    prepared: &PreparedNativeCombatCast,
    spell: &SpellDefinition,
) -> Result<crate::durability::spell_items_abi::SpellItemTransactionRequest, SpellCastDisposition> {
    use crate::durability::spell_items_abi::{SourceCasterOrigin, SpellItemTransactionRequest};
    let b = prepared.batch();
    let profile = spell
        .authored
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    let cost = crate::spell::companion_lifecycle::familiar_cost_binding(
        &prepared.before,
        &prepared.paid,
        b.anchor.as_ref().ok_or(SpellCastDisposition::Rejected)?,
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let transaction_id = nonce(
        b"oteryn:native-cast-source:v1",
        b.caster,
        b.command.game_session_id(),
        b.command.command_id().get(),
        &[],
    );
    Ok(SpellItemTransactionRequest {
        swing_ordinal: None,
        command: b.command,
        spell: crate::durability::item_mint::TypedDefinitionRef {
            family: "Spell".into(),
            production_key: profile.header.identity.key.clone(),
            revision_ref: profile.header.identity.revision.clone(),
        },
        catalog_digest: prepared.facts_binding.content_digest,
        transaction_id,
        event_id: nonce(
            b"oteryn:native-cast-effects:v1",
            b.caster,
            b.command.game_session_id(),
            b.command.command_id().get(),
            format!("{b:?}").as_bytes(),
        ),
        cost,
        caster_origin: Some(SourceCasterOrigin {
            actor: b.caster,
            character_lease_generation: b.current_lease_generation,
        }),
        operations: prepared.item_operations.clone(),
        direct_companion: prepared.direct_companion.as_ref().map(|companion|
            crate::durability::spell_item_transaction::PreparedDirectCompanionAcquisition::from_reservation(
                transaction_id, &companion.reservation)).transpose().map_err(|_| SpellCastDisposition::Rejected)?,
        companion: prepared.corpse_companion.as_ref().map(|companion| {
            crate::durability::spell_item_transaction::PreparedCompanionAcquisition::from_spawn(
                transaction_id,
                &companion.spawn,
            )
        }).transpose().map_err(|_| SpellCastDisposition::Rejected)?,
    })
}

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    /// Retry the retained original before durable control loss removes its current
    /// source authority. Pending keeps the actor and original command outstanding. The lane
    /// comes first, so an attempt parked in `unresolved` is resolved before the marker is read.
    pub(in crate::gameplay_transport) async fn reconcile_pending_native_for_control_loss<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<NativeCastDispatch> {
        let Some(mut permit) = self.optional_spell_lane_permit().await else {
            return self
                .states
                .spell_states
                .lock()
                .await
                .has_pending_native(actor, session)
                .then_some(NativeCastDispatch::Pending);
        };
        let original = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_native
                .iter()
                .find(|p| p.is_for(actor, session))
                .map(|p| (p.command.command_id().get(), p.intent.clone()))
        };
        let (command, (intent, rune, parameter, legacy)) = original?;
        let result = self
            .cast_native_combat_inner(
                actor,
                session,
                command,
                &intent,
                rune,
                legacy,
                parameter,
                &mut None,
                access,
                true,
                Some(&mut permit),
            )
            .await;
        if self
            .states
            .spell_states
            .lock()
            .await
            .has_pending_native(actor, session)
        {
            Some(NativeCastDispatch::Pending)
        } else {
            Some(result)
        }
    }

    /// The resolver of a native attempt parked in `unresolved` (ARCH-SPELL-LOCK-2 §1.6): the
    /// control-loss retry path with the original attempt, which the caller moved into the
    /// caster's marker. An attempt the pass does not install or release goes back into
    /// `unresolved`.
    pub(in crate::gameplay_transport) async fn resolve_parked_native(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = super::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_native,
            actor,
            session,
        );
        let Some((command, (cast, rune, parameter, legacy))) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let dispatch = self
            .cast_native_combat_inner(
                actor,
                session,
                command,
                &cast,
                rune,
                legacy,
                parameter,
                &mut None,
                &access,
                true,
                Some(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            super::PendingSpellMarker::take_attempt(&mut states.pending_native, actor, session)
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_native)
                .park();
        }
        dispatch_outcome_token(&dispatch)
    }
    /// A missing registered source owner is passed explicitly by the caller and
    /// remains unknown. No default Premium, learned spell or Wheel grant is added.
    pub(in crate::gameplay_transport) async fn cast_native_combat<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
    ) -> NativeCastDispatch {
        self.cast_native_combat_inner(
            actor, session, command_id, intent, None, None, None, &mut None, access, false, None,
        )
        .await
    }
    /// The live session and Character fence of a cast, read before the cast takes the lane.
    async fn read_cast_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        CharacterAuthorityError,
    > {
        use crate::durability::character_progression::CurrentCharacterGameplayFence;
        use crate::durability::fresh_admission::FreshAdmissionStore;
        let (current, _) = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await?;
        if current.session_state() != crate::foundation::GameSessionState::Active {
            return Ok(None);
        }
        let Ok(character) =
            crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
        else {
            return Ok(None);
        };
        let record = self
            .root
            .read_current_character(self.character, character)
            .await?;
        Ok(Some(CurrentCharacterGameplayFence {
            character_id: character,
            game_session_id: session,
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
            expected_character_revision: record.revision,
        }))
    }
    /// [`Self::read_cast_fence`], repeated on a busy holder within one command window if the
    /// caller `waits`.
    pub(in crate::gameplay_transport) async fn read_cast_fence_in_turn(
        &self,
        session: GameSessionId,
        waits: bool,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        CharacterAuthorityError,
    > {
        use super::super::{AdmissionRefusal, AdmissionRetryBudget};
        let budget = waits.then(|| AdmissionRetryBudget::for_command(self.root));
        loop {
            let read = self.read_cast_fence(session).await;
            let busy = matches!(&read, Err(CharacterAuthorityError::Unavailable(error))
                if error.is_holder_unavailable());
            let repeats = match &budget {
                Some(budget) if busy => {
                    budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                }
                _ => false,
            };
            if !repeats {
                return read;
            }
        }
    }
    /// Answers a cast which could not reach its owner write. Contention refuses a fresh
    /// foreground cast or rune. A refused rune also flags the busy holder, so its command
    /// repeats within its window. Any other error, and every retained original, keeps its command.
    pub(in crate::gameplay_transport) async fn settle_unreached_cast(
        &self,
        caller: CastCaller,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        if caller != CastCaller::Reconcile && is_cast_contention(error) {
            let settled = self
                .refuse_unstarted_native_cast(exit, actor, command, native)
                .await;
            if caller == CastCaller::Rune
                && matches!(settled, NativeCastDispatch::Outcome(_))
                && let CharacterAuthorityError::Unavailable(error) = error
            {
                crate::gameplay_transport::flag_checkout_ref(error);
            }
            return settled;
        }
        caller.keep_pending(exit, authority_error_token(error))
    }
    /// [`Self::settle_unreached_cast`] for a rune step before the cast itself.
    pub(in crate::gameplay_transport) async fn settle_unreached_rune(
        &self,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
    ) -> NativeCastDispatch {
        let (Some(native), Ok(command)) = (
            self.active_generation
                .and_then(|active| active.native_gameplay()),
            crate::foundation::CommandId::new(command_id),
        ) else {
            return CastCaller::Rune.keep_pending(exit, authority_error_token(error));
        };
        let command = CommandRef::new(session, command);
        self.settle_unreached_cast(CastCaller::Rune, exit, error, actor, command, native)
            .await
    }
    /// A failed read can refuse a fresh cast, but an original cast may
    /// already have a retained attempt or a committed result to replay.
    pub(in crate::gameplay_transport) async fn refuse_unstarted_native_cast(
        &self,
        exit: &'static str,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        let session = command.game_session_id();
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_ok()
            && runtime.content_pin().server_artifact_digest() == native.source_digest()
            && !states.has_pending_spell_commit(actor, session)
            && let Ok(lease) = runtime.bound_attacker_lease(actor, session)
            && matches!(
                runtime.retained_spell_batch(
                    actor,
                    lease.character_id(),
                    lease.generation(),
                    command
                ),
                Ok(None)
            )
        {
            crate::gameplay_transport::operator_event(&format!(
                "event=spell_cast_refused_unstarted exit={exit}"
            ));
            NativeCastDispatch::Outcome(super::SpellCastOutcome::rejected())
        } else {
            CastCaller::Foreground.keep_pending(exit, "original_unsettled")
        }
    }

    /// Gated legacy USE port: the current Item owner resolves the revision for a fresh
    /// direct source; a retained attempt keeps its original instance and revision.
    pub(in crate::gameplay_transport) async fn cast_rune_item<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        rune: &ItemSpellCastIntent,
        legacy: LegacyRuneUse,
        access: &A,
    ) -> NativeCastDispatch {
        if self
            .spells
            .indexed(rune.intent.spell)
            .is_some_and(native_companion_item_cast::applicable)
        {
            return self
                .cast_native_combat_inner(
                    actor,
                    session,
                    command_id,
                    &rune.intent,
                    Some(*rune),
                    Some(legacy),
                    None,
                    &mut None,
                    access,
                    false,
                    None,
                )
                .await;
        }
        let mut permit = match self.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(error) => {
                return self
                    .settle_unreached_rune("rune_lane", &error.into(), actor, session, command_id)
                    .await;
            }
        };
        let mut rune = *rune;
        if rune.expected_state_revision == 0 {
            rune.expected_state_revision = match self
                .current_legacy_rune_revision(&permit, actor, session, command_id, &rune, &legacy)
                .await
            {
                Ok(revision) => revision,
                Err(outcome) => {
                    if matches!(&outcome, NativeCastDispatch::Outcome(cast)
                        if cast.disposition == SpellCastDisposition::Rejected)
                    {
                        crate::gameplay_transport::command_refused(
                            command_id,
                            "rune_revision_unread",
                        );
                    }
                    return outcome;
                }
            };
        }
        self.cast_native_combat_inner(
            actor,
            session,
            command_id,
            &rune.intent,
            Some(rune),
            Some(legacy),
            None,
            &mut None,
            access,
            false,
            Some(&mut permit),
        )
        .await
    }
    pub(in crate::gameplay_transport) async fn cast_named_player_parameters<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        parameter: &ParameterSpellCastIntent,
        access: &A,
    ) -> super::parameter_cast::ParameterCastDispatch {
        let mut output = None;
        let cast = self
            .cast_native_combat_inner(
                actor,
                session,
                command_id,
                &parameter.intent,
                None,
                None,
                Some(parameter.clone()),
                &mut output,
                access,
                false,
                None,
            )
            .await;
        super::parameter_cast::ParameterCastDispatch {
            cast,
            result: output,
        }
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    async fn cast_native_combat_inner<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        rune: Option<ItemSpellCastIntent>,
        legacy: Option<LegacyRuneUse>,
        parameter: Option<ParameterSpellCastIntent>,
        parameter_output: &mut Option<ParameterSpellCastResult>,
        access: &A,
        reconcile_only: bool,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        let _ground_change = super::super::loop_move::GroundChange(Some(&self.states.loop_ground));
        use crate::durability::item_transfer::CurrentCharacterItemFence;
        use crate::durability::{
            DurabilityError, spell_item_transaction as item_tx,
            spell_items_abi::SpellItemTransactionOutcome,
        };
        use crate::foundation::CommandId;
        let Some((spell, active_spell)) = self.spells.source_indexed(intent.spell) else {
            return NativeCastDispatch::NotApplicable;
        };
        if !from_memory::is_combat_cast(spell)
            && !native_world_item_cast::applicable(spell)
            && !native_companion_item_cast::applicable(spell)
            && !native_companion_item_cast::direct_applicable(spell)
        {
            return NativeCastDispatch::NotApplicable;
        }
        let animate = native_companion_item_cast::applicable(spell);
        let caller = if reconcile_only {
            CastCaller::Reconcile
        } else if rune.is_some() {
            CastCaller::Rune
        } else {
            CastCaller::Foreground
        };
        let rejected = move |reason: &'static str| {
            if caller != CastCaller::Reconcile {
                crate::gameplay_transport::command_refused(command_id, reason);
            }
            NativeCastDispatch::Outcome(super::SpellCastOutcome::rejected())
        };
        let retry_read = || {
            if legacy.is_some() && !reconcile_only {
                NativeCastDispatch::RuneRefused(
                    oteryn_protocol_oteryn::world_object::UseDisposition::StaleState,
                )
            } else {
                caller.keep_pending("live_read", "owner_moved")
            }
        };
        // One that lies on the tile in memory alone is saved first.
        if animate
            && let SpellTarget::Position(at) = &intent.target
            && self.states.journal.get().is_some_and(|journal| {
                // The codec of `spell_items_abi::decode_ground_cell`.
                let (x, y) = (at.x.to_be_bytes(), at.y.to_be_bytes());
                journal.store_corpses_on(&[&x[..], &y[..], &at.floor.to_be_bytes()].concat())
            })
        {
            return retry_read();
        }
        // Animate Dead takes a corpse with what is in it, and finds it in its transaction. The
        // caller may hold the lane, so it is retried after loot is saved.
        let corpse_write = animate.then(|| self.states.corpse_write(Corpses::Any));
        if matches!(corpse_write, Some(None)) {
            return retry_read();
        }
        if parameter.as_ref().is_some_and(|p| {
            p.intent != *intent
                || intent.target != SpellTarget::None
                || intent.aim_at_target
                || rune.is_some()
                || !(super::parameter_cast::named_player_spell(spell)
                    || native_companion_item_cast::direct_applicable(spell))
        }) {
            return rejected("cast_parameter");
        }
        let needs_revision =
            animate && legacy.is_some() && rune.is_some_and(|r| r.expected_state_revision == 0);
        if rune.as_ref().is_some_and(|r| {
            (!needs_revision && oteryn_protocol_oteryn::actor_spell_item_v2::encode_item_spell_cast_intent(r).is_err())
                || (r.target_item.is_some() && !matches!(&spell.execution,Execution::NativeProfile(p) if p.spell()["execution"]["native_behavior"]["key"]=="tile_item_operation" && p.spell()["execution"]["native_behavior"]["parameters"]["operation"]=="mimic_item"))
        }) {return rejected("cast_rune_target");}
        match (&spell.carrier, rune.as_ref()) {
            (crate::spell::Carrier::Rune { .. }, None) => {
                return NativeCastDispatch::Outcome(super::SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::NotAvailable,
                    vitals: None,
                });
            }
            (crate::spell::Carrier::Instant { .. }, Some(_)) => return rejected("cast_carrier"),
            (_, Some(r))
                if r.intent != *intent
                    || (r.expected_state_revision == 0 && !needs_revision)
                    || r.rune_item_instance[6] >> 4 != 7
                    || r.rune_item_instance[8] >> 6 != 2 =>
            {
                return rejected("cast_rune_request");
            }
            _ => {}
        }

        if !active_spell || command_id == 0 {
            return rejected("cast_inactive_spell");
        }
        let Some(active) = self.active_generation else {
            return rejected("cast_generation");
        };
        let Some(native) = active.native_gameplay() else {
            return rejected("cast_content");
        };
        let Some(room) = self.rooms().gate_native_combat_cast() else {
            return rejected("cast_room");
        };
        let Ok(command) = CommandId::new(command_id).map(|id| CommandRef::new(session, id)) else {
            return rejected("cast_command_id");
        };
        // What this cast reads about its caster serves the next one, if it writes no more than
        // its receipt.
        let note = self.states.owner_copies.note(session);
        let keeps = self.casts_from_memory()
            && !animate
            && (rune.is_none() || legacy.is_some())
            && parameter.is_none();
        // A refused checkout has issued nothing, and no lane or Channel guard is held yet. The
        // client does not send a refused cast again, so a fresh cast waits here for its holder
        // turn within one command window. The other callers hold the lane or keep their original
        // pending.
        let waits = caller == CastCaller::Foreground && lane.is_none();
        let fence = match self.read_cast_fence_in_turn(session, waits).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return rejected("cast_no_fence"),
            Err(error) => {
                return self
                    .settle_unreached_cast(caller, "fence_read", &error, actor, command, native)
                    .await;
            }
        };
        let animate_snapshot = if animate {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                return retry_read();
            };
            let Ok(objects) = self.door.try_lock() else {
                return retry_read();
            };
            let Some(snapshot) = native_animate_read::AnimateSnapshot::capture(
                &runtime, &states, actor, session, room, &objects, native, spell, intent,
            ) else {
                return rejected("cast_animate_target");
            };
            Some(snapshot)
        } else {
            None
        };
        let staged_items = if let (Some(snapshot), Some(rune)) = (&animate_snapshot, rune)
            && lane.is_none()
        {
            match native_animate_read::stage_item_revisions(
                self,
                fence,
                snapshot,
                rune.rune_item_instance,
            )
            .await
            {
                Ok(Some(staged)) => Some(staged),
                Ok(None) | Err(_) => return retry_read(),
            }
        } else {
            None
        };
        let rune = if needs_revision {
            let (Some(mut rune), Some(revision)) = (
                rune,
                staged_items.as_ref().and_then(|items| items.rune_revision),
            ) else {
                return rejected("cast_rune_revision");
            };
            rune.expected_state_revision = revision;
            if oteryn_protocol_oteryn::actor_spell_item_v2::encode_item_spell_cast_intent(&rune)
                .is_err()
            {
                return rejected("cast_rune_request");
            }
            Some(rune)
        } else {
            rune
        };
        let staged_group = if animate && lane.is_none() {
            match self
                .root
                .read_familiar_group(self.character, self.holder, fence)
                .await
            {
                Ok(Some(group)) => Some(group),
                _ => return retry_read(),
            }
        } else {
            None
        };
        // Lock order (§1.2): the lane before any Channel guard.
        let mut acquired;
        let permit = match lane {
            Some(permit) => permit,
            None => {
                acquired = match self.cast_spell_lane_permit().await {
                    Ok(permit) => permit,
                    Err(error) => {
                        return self
                            .settle_unreached_cast(
                                caller,
                                "spell_lane",
                                &error.into(),
                                actor,
                                command,
                                native,
                            )
                            .await;
                    }
                };
                &mut acquired
            }
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = if animate {
            match self.states.spell_states.try_lock() {
                Ok(states) => states,
                Err(_) => return retry_read(),
            }
        } else {
            self.states.spell_states.lock().await
        };
        if animate_snapshot
            .as_ref()
            .is_some_and(|snapshot| !snapshot.is_current(&runtime, &states, actor, fence))
        {
            return retry_read();
        }
        if runtime.player_control_facts(actor, session).is_err()
            || runtime.owner_fence().is_err()
            || runtime.content_pin().server_artifact_digest() != native.source_digest()
        {
            return rejected("cast_authority");
        }
        let Ok(attacker) = CharacterId::decode(fence.character_id.as_bytes()) else {
            return rejected("cast_caster");
        };
        match replay_with_rune(
            &mut runtime,
            &mut states,
            actor,
            attacker,
            fence.character_lease_generation,
            command,
            intent,
            rune.as_ref(),
            legacy.as_ref(),
            parameter.as_ref(),
            parameter_output,
        ) {
            Ok(Some(replayed)) => {
                self.record_spell_kills(&mut runtime, &states, std::iter::once(&replayed))
                    .await;
                return NativeCastDispatch::Outcome(super::SpellCastOutcome {
                    refusal_detail: None,
                    disposition: parameter_output
                        .as_ref()
                        .map_or(SpellCastDisposition::Cast, |r| r.disposition),
                    vitals: super::observe_vitals(&runtime, &states, actor, session),
                });
            }
            Ok(None) => {}
            Err(_) => return rejected("cast_replay"),
        }
        // Known replay above needs no new spectator/name read. An unresolved
        // original attempt likewise keeps its original numeric observation.
        let native_health_names = if animate
            || states
                .pending_native
                .iter()
                .any(|marker| marker.is_for(actor, session))
        {
            None
        } else {
            let prepared = match self.capture_native_health_names(&runtime) {
                Ok(prepared) => prepared,
                Err(()) => return caller.keep_pending("health_names", "capture_refused"),
            };
            let read = if prepared.requires_sql() {
                drop(states);
                drop(runtime);
                let read = self
                    .read_prepared_native_health_names(permit, prepared)
                    .await;
                runtime = self.runtime.lock().await;
                states = if animate {
                    match self.states.spell_states.try_lock() {
                        Ok(states) => states,
                        Err(_) => return caller.keep_pending("health_names", "states_busy"),
                    }
                } else {
                    self.states.spell_states.lock().await
                };
                if runtime.player_control_facts(actor, session).is_err()
                    || runtime.owner_fence().is_err()
                    || runtime.content_pin().server_artifact_digest() != native.source_digest()
                {
                    return caller.keep_pending("health_names", "owner_moved");
                }
                read
            } else {
                prepared.unread() // No SQL and no lock churn for ordinary frames.
            };
            // The observations pin every pose, so they are taken from these names only
            // after the pass holds the Channel guards again.
            match self.seal_native_health_names(&runtime, read) {
                Ok(names) => Some(names),
                // Only the captured frame/owner authority mismatch is fatal
                // here. Missing names leave no proof; an actually selected
                // HealthForgotten target fails at numeric qualification.
                Err(()) => return caller.keep_pending("health_names", "frame_moved"),
            }
        };
        let animate_objects = if animate {
            let Ok(objects) = self.door.try_lock() else {
                return caller.keep_pending("animate", "objects_busy");
            };
            Some(objects)
        } else {
            None
        };
        let animate_attack = if animate {
            let Ok(attack) = self.states.attack.try_lock() else {
                return caller.keep_pending("animate", "attack_busy");
            };
            Some(attack)
        } else {
            None
        };
        let marker_intent: NativeMarkerIntent = (*intent, rune, parameter.clone(), legacy.clone());
        // The marker (§1.4) stays for the whole pass; the pass holds the attempt itself.
        let retained = match states
            .pending_native
            .iter_mut()
            .find(|p| p.is_for(actor, session))
        {
            Some(marker) => {
                if marker.intent != marker_intent || marker.command != command {
                    return caller.keep_pending("marker", "other_original");
                }
                match marker.attempt.take() {
                    Some(attempt) => Some(attempt),
                    // The lane is held and holds nothing, so no pass or parked record owns it.
                    None => return caller.keep_pending("marker", "original_absent"),
                }
            }
            None => {
                // Recheck live conditions only for fresh runes, after resolving retained work.
                if rune.is_some()
                    && states.get(&runtime, actor, session).is_some_and(|state| {
                        super::cast_condition_gate(
                            &runtime,
                            actor,
                            session,
                            state,
                            spell,
                            self.owner_now(),
                        )
                        .is_some()
                    })
                {
                    return NativeCastDispatch::RuneRefused(
                        oteryn_protocol_oteryn::world_object::UseDisposition::RequirementNotMet,
                    );
                }
                if legacy.as_ref().is_some_and(|l| {
                    l.fence
                        != CurrentCharacterItemFence {
                            character_id: fence.character_id,
                            game_session_id: session,
                            connection_generation: fence.connection_generation,
                            character_lease_generation: fence.character_lease_generation,
                            runtime_scope: fence.runtime_scope,
                            scope_ownership_generation: fence.scope_ownership_generation,
                        }
                }) {
                    return rejected("cast_rune_fence");
                }
                if let Some(legacy) = legacy.as_ref()
                    && let Err(disposition) =
                        self.reprove_player_rune_tile(&runtime, &states, actor, spell, legacy)
                {
                    return NativeCastDispatch::RuneRefused(disposition);
                }
                if reconcile_only
                    || states.retained_casts_full(states.pending_native.len())
                    || states.pending_native.try_reserve(1).is_err()
                {
                    return rejected("cast_pending_full");
                }
                states.pending_native.push(super::PendingSpellMarker {
                    actor,
                    session,
                    command,
                    intent: marker_intent.clone(),
                    attempt: None,
                });
                None
            }
        };
        // A cancelled pass parks what it holds, so the marker is always settled (§1.6).
        let writer = SpellWriterPass::new(
            permit,
            retained,
            UnresolvedSpellCommit::park_native,
            UnresolvedSpellCommit::park_vacant(ParkedMarkerKind::Native, actor, session),
        );
        let objects = match animate_objects {
            Some(objects) => objects,
            None => self.door.lock().await,
        };
        #[cfg(test)]
        let _ = CAST_OWNER_LOCK_WAIT.try_with(|notify| notify.notify_one());
        let mut attack = match animate_attack {
            Some(attack) => attack,
            None => self.states.attack.lock().await,
        };
        let checkout = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(true)
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                Err(is_cast_contention(&error.into()))
            }
        };
        let pass = match checkout {
            Ok(pass) => pass,
            Err(contended) => {
                drop(attack);
                drop(objects);
                let (leftover, parked) = writer.finish();
                let unstarted = leftover.is_none() && !parked;
                super::PendingSpellMarker::settle(
                    &mut states.pending_native,
                    actor,
                    session,
                    command,
                    marker_intent,
                    leftover,
                    parked,
                );
                if caller == CastCaller::Foreground
                    && contended
                    && unstarted
                    && still_owns_cast(&runtime, &states, actor, session, attacker, &fence)
                {
                    return rejected("cast_checkout");
                }
                return caller.keep_pending("checkout", "original_unsettled");
            }
        };
        let intent = *intent;
        // SPELL-TARGET-1: the held attack target (ATTACK-0 §4), read last in the lock order.
        let (held_target, pvp_modes) = {
            // Best-effort allocation before SQL/installation; failure grants no activity.
            attack.prepare_shared_experience_record(&runtime, actor, session);
            // ATTACK-0 §4 (as amended by #2106): a `pacified` caster holds no target.
            attack.settle_pacified_target(&runtime, &states, actor, session);
            attack.settle_invisible_target(&runtime, &states, actor, session, self.owner_now());
            let state = attack.combat_state(actor, session, self.owner_now());
            (state.target, attack.expert_modes(actor, session))
        };
        drop(attack);
        // The attempt lives in the external context before any committing await. Deadline
        // cancellation cannot discard the original normalized occurrence: before the commit
        // window it stays in the context, after it the window parks it in the lane.
        let mut context = (
            self,
            access,
            writer,
            (!animate).then_some((runtime, states, objects)),
            parameter_output,
            native_health_names,
        );
        let result=pass.run_with_context(&mut context,move|holder,deadline,ctx|Box::pin(async move{
            let (owner,access,writer,guards,parameter_output,native_health_names)=ctx;
            let owner=*owner;
            let (permit,pending)=writer.parts();
            let retry_read=|| if legacy.is_some() && !reconcile_only {
                Ok(NativeCastDispatch::RuneRefused(oteryn_protocol_oteryn::world_object::UseDisposition::StaleState))
            }else{
                Err(DurabilityError::Unavailable)
            };
            let active=owner.active_generation.ok_or(DurabilityError::Unavailable)?;
            let content=active.native_gameplay().ok_or(DurabilityError::Unavailable)?;
            let room=owner.rooms().gate_native_combat_cast().ok_or(DurabilityError::Unavailable)?;
            let spell=owner.spells.indexed(intent.spell).ok_or(DurabilityError::Unavailable)?;
            let item_fence=CurrentCharacterItemFence{character_id:fence.character_id,game_session_id:session,
                connection_generation:fence.connection_generation,character_lease_generation:fence.character_lease_generation,
                runtime_scope:fence.runtime_scope,scope_ownership_generation:fence.scope_ownership_generation};
            // §1.5: the caster's rows are read without the Channel guards. The guarded span
            // below proves the owner again before any effect.
            let span=SpanCast{active,room,spell,actor,session};
            let (mut detached_source,mut span_reads)=if animate{(None,None)}else{
                let (runtime,states,objects)=guards.take().ok_or(DurabilityError::Unavailable)?;
                let source=rune.as_ref().filter(|_|pending.as_ref().is_none_or(|attempt|attempt.legacy.is_some()))
                    .map(|_|rune_item_cast::source_context(session,&runtime,room,content,spell));
                let planned=plan_reads(&runtime,&states,spell,&intent,parameter.is_some(),actor,
                    legacy.as_ref().and_then(|r|r.creature).or(held_target),owner.owner_now(),pending.as_ref());
                (source,Some(span.plan(&runtime,&states,&objects,planned,pending.as_ref())))
            };
            let mut tx=item_tx::begin_field_owner_transaction(holder,deadline).await?;
            if animate {
                sqlx::query("SET LOCAL lock_timeout = '1ms'").execute(&mut **tx).await?;
            }
            let authority=match item_tx::assert_spell_item_authority_in_transaction(&mut tx,permit,owner.root,owner.character,
                owner.holder,&item_fence,command,content.source_digest()).await{
                Ok(authority)=>authority,
                Err(_) if animate && pending.is_none()=>return retry_read(),
                Err(_)=>return Err(DurabilityError::Unavailable),
            };
            let (mut held_target,mut pvp_modes)=(held_target,pvp_modes);
            let mut detached_read=None;
            let mut detached_promotion=None;
            let mut detached_skull_clear=None;
            // `None`: S reserves the rune itself. `Some(None)`: the reservation was refused.
            let mut detached_reservation=None;
            let mut detached_reconnect=None;
            let mut detached_talisman=None;
            let mut kept_talisman=None;
            let mut harmed=false;
            let mut named_read=None;
            let mut pvp_reads=super::super::pvp_live::PvpPairReads::default();
            if !animate {
                detached_read=Some(super::super::spell_access_facts::read_owned_cast_facts_in_transaction(
                    &mut tx,owner.root,owner.character,owner.holder,&item_fence,command,active,
                ).await.map_err(|_|DurabilityError::Unavailable)?);
                if !super::super::pvp_live::skull_permits_spell(spell,held_target.is_some()) {
                    detached_skull_clear=Some(super::super::pvp_live::black_skull_is_clear(&mut tx,&authority).await);
                }
                if pending.is_none(){
                    detached_promotion=Some(crate::durability::character_promotion::read_durable_promotion(
                        &mut tx,fence.character_id).await?);
                    // A cast that is refused later has read this one row for nothing.
                    detached_talisman=Some(crate::durability::task_board::read_talisman_in_transaction(&mut tx,fence).await);
                }
                if let (Some(source),Some(r))=(detached_source.take(),rune.as_ref()) {
                    detached_reservation=Some(match source{
                        Ok((definition,placement))=>rune_item_cast::reserve_at(
                            &mut tx,&authority,content,r,&definition,&placement).await.ok(),
                        Err(_)=>None,
                    });
                }
                detached_reconnect=crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(
                    &mut tx,&authority,&pending.as_ref().map_or(fence,|attempt|attempt.fence),&item_fence).await?;
                if pending.is_none() && !native_companion_item_cast::direct_applicable(spell)
                    && let Some(parameter)=parameter.as_ref() {
                    named_read=Some(super::parameter_cast::read_named_player_in_transaction(
                        &mut tx,owner.root,&authority,parameter).await);
                }
            }
            let mut rereads=0_u8;
            let mut attack_target=legacy.as_ref().and_then(|r|r.creature).or(held_target);
            let mut animate_read=None;
            let (verdict,harm)='span: loop {
            if let Some(reads)=span_reads.take() {
                // No Channel guard is held here.
                if detached_skull_clear.is_none() && !super::super::pvp_live::skull_permits_spell(spell,held_target.is_some()) {
                    detached_skull_clear=Some(super::super::pvp_live::black_skull_is_clear(&mut tx,&authority).await);
                }
                if let (Some(Ok((definition,placement))),Some(r))=(detached_source.take(),rune.as_ref()) {
                    detached_reservation=Some(rune_item_cast::reserve_at(
                        &mut tx,&authority,content,r,&definition,&placement).await.ok());
                }
                let detached_tiles=match reads.tiles {
                    Some((map,tiles))=>Some(map.prefetch(&mut tx,&authority,room,tiles.into_iter().map(cell)).await
                        .map_err(|_|DurabilityError::Unavailable)?),
                    None=>None,
                };
                pvp_reads=super::super::pvp_live::PvpPairReads::read(&mut tx,owner.root,&authority,room,reads.players).await?;
                if let Some(present)=reads.party {
                    unless_failed(item_tx::keep_world_party_in_transaction(&mut tx,owner.root,&authority,&present).await)?;
                }
                if let Some(observed)=reads.taints {
                    unless_failed(item_tx::keep_soul_war_caster_taints_in_transaction(&mut tx,&authority,observed).await)?;
                }
                #[cfg(test)]
                super::super::rune_use_bridge::test_faults::after_read(
                    super::super::rune_use_bridge::test_faults::Read::Caster).await;
                let runtime=owner.runtime.lock().await;
                let states=owner.states.spell_states.lock().await;
                if !runtime.owner_fence().is_ok_and(|scope|scope.is_current_for_scope(
                    item_fence.runtime_scope,item_fence.scope_ownership_generation))
                    || runtime.player_control_facts(actor,session).is_err()
                    || runtime.content_pin().server_artifact_digest()!=content.source_digest() {
                    return Err(DurabilityError::Unavailable);
                }
                if pending.is_none() {
                    // The checks of a fresh rune use, on the state the guards show now.
                    if rune.is_some() && states.get(&runtime,actor,session).is_some_and(|state|
                        super::cast_condition_gate(&runtime,actor,session,state,spell,owner.owner_now()).is_some()) {
                        return Ok(NativeCastDispatch::RuneRefused(
                            oteryn_protocol_oteryn::world_object::UseDisposition::RequirementNotMet));
                    }
                    if let Some(legacy)=legacy.as_ref()
                        && let Err(disposition)=owner.reprove_player_rune_tile(&runtime,&states,actor,spell,legacy) {
                        return Ok(NativeCastDispatch::RuneRefused(disposition));
                    }
                }
                // The reservation names the caster's tile; a caster that stepped reserves again.
                if let Some(Some(reserved))=&detached_reservation {
                    let source=rune_item_cast::source_context(session,&runtime,room,content,spell);
                    if !source.as_ref().is_ok_and(|(_,placement)|*placement==reserved.consumption().caster_ground) {
                        detached_reservation=None;
                        detached_source=Some(source);
                    }
                }
                let objects=owner.door.lock().await;
                // The held target may have been switched, cleared or lost during the reads.
                let mut attack=owner.states.attack.lock().await;
                attack.settle_pacified_target(&runtime,&states,actor,session);
                attack.settle_invisible_target(&runtime,&states,actor,session,owner.owner_now());
                held_target=attack.combat_state(actor,session,owner.owner_now()).target;
                pvp_modes=attack.expert_modes(actor,session);
                drop(attack);
                attack_target=legacy.as_ref().and_then(|r|r.creature).or(held_target);
                // Only a held target that was lost during the reads leaves the skull unread.
                let skull_unread=detached_skull_clear.is_none()
                    && !super::super::pvp_live::skull_permits_spell(spell,held_target.is_some());
                if (detached_source.is_some() || skull_unread) && rereads<SPAN_REREADS {
                    rereads+=1;
                    let planned=plan_reads(&runtime,&states,spell,&intent,parameter.is_some(),actor,
                        attack_target,owner.owner_now(),pending.as_ref());
                    span_reads=Some(span.plan(&runtime,&states,&objects,planned,pending.as_ref()));
                    continue 'span;
                }
                if let Some(tiles)=detached_tiles {
                    authority.serve_tiles(tiles,room,&runtime,&*objects);
                }
                // Preparation below re-resolves the original target under these guards;
                // the transaction keeps the rune row locked.
                *guards=Some((runtime,states,objects));
            }
            if let Some(snapshot)=&animate_snapshot && animate_read.is_none() {
                let rune=rune.as_ref().ok_or(DurabilityError::Unavailable)?;
                let read=match Box::pin(native_animate_read::AnimateRead::read(owner,&mut tx,&authority,snapshot,fence,
                    pending.as_ref().map_or(fence,|attempt|attempt.fence),active,content,rune,pending.is_none())).await{
                    Ok(read)=>read,
                    Err(_) if pending.is_none()=>return retry_read(),
                    Err(error)=>return Err(error),
                };
                if pending.is_none() && (staged_group.as_ref().is_some_and(|group| group!=&read.group)
                    || staged_items.as_ref().zip(read.corpse.as_ref().ok())
                        .is_some_and(|(staged,corpse)| !staged.matches_corpse(corpse))) {
                    return retry_read();
                }
                let (runtime,states,objects)=match animate_guards(owner){
                    Ok(guards)=>guards,
                    Err(_) if pending.is_none()=>return retry_read(),
                    Err(error)=>return Err(error),
                };
                if !snapshot.is_current(&runtime,&states,actor,fence)
                    || !native_animate_read::AnimateRead::geometry_is_current(snapshot,room,&runtime,&objects) {
                    return if pending.is_none(){retry_read()}else{Err(DurabilityError::Unavailable)};
                }
                *guards=Some((runtime,states,objects));
                animate_read=Some(read);
            }
            // S (§1.1): the guarded span, through the staged installation and the verdict.
            break {
                let (runtime,states,objects)=match guards.as_mut(){
                    Some((runtime,states,objects))=>(&mut **runtime,&mut **states,&**objects),
                    None=>return Err(DurabilityError::Unavailable),
                };
                let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                let qualify_owned=|animate_read:&Option<native_animate_read::AnimateRead>,runtime:&ChannelRuntimeV1,state:&PlayerSpellState,now:u64|{
                    let read=animate_read.as_ref().map(|read|&read.owned).or(detached_read.as_ref())
                        .ok_or(DurabilityError::Unavailable)?;
                    super::super::spell_access_facts::qualify_owned_cast_read(read,command,&item_fence,
                        runtime,actor,state,active,*access,now).map_err(|_|DurabilityError::Unavailable)
                };
                let mut owned=qualify_owned(&animate_read,runtime,state,owner.owner_now().get())?;
                owner.install_cast_proficiency(spell, &mut owned);
                let skull_allows=native_companion_item_cast::applicable(spell)
                    || super::super::pvp_live::skull_permits_spell(spell,held_target.is_some())
                    || match detached_skull_clear {
                        Some(clear)=>clear,
                        // The caster kept losing its target while the skull was read.
                        None=>super::super::pvp_live::black_skull_is_clear(&mut tx,&authority).await,
                    };
                if pending.is_none(){
                    if !skull_allows {
                        *guards=None;
                        Box::pin(refusal_on_live_transaction(&mut tx)).await?;
                        let refused=rejected("cast_black_skull");
                        // `Spell::playerSpellCheck` answers RETURNVALUE_NOTPOSSIBLE.
                        return Ok(if legacy.is_some() {
                            NativeCastDispatch::RuneRefused(oteryn_protocol_oteryn::world_object::UseDisposition::NotPossible)
                        } else {
                            refused
                        });
                    }
                    let promoted=animate_read.as_ref().map(|read|read.promoted).or(detached_promotion)
                        .ok_or(DurabilityError::Unavailable)?;
                    if states.apply_current_premium(runtime,actor,session,&owned,owner.owner_now().get(),promoted)
                        .map_err(|_|DurabilityError::Unavailable)? {
                        let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                        owned=qualify_owned(&animate_read,runtime,state,owner.owner_now().get())?;
                        owner.install_cast_proficiency(spell, &mut owned);
                    }
                    let now=owner.owner_now();
                    let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                    if matches!(state.source_party_vocation(),crate::spell::Vocation::Monk|crate::spell::Vocation::ExaltedMonk){
                        runtime.assert_actor_spell_unreserved(actor).map_err(|_|DurabilityError::Unavailable)?;
                        let world=super::super::party_spell_owner::read_source_party_world_in_transaction(
                            &mut tx,owner.root,&authority,runtime,states,actor,session).await.map_err(|_|DurabilityError::Unavailable)?;
                        let changed=states.get_mut(runtime,actor,session).ok_or(DurabilityError::Unavailable)?
                            .tick_with_world(now,&world).map_err(|_|DurabilityError::Unavailable)?;
                        if changed {
                            let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                            owned=qualify_owned(&animate_read,runtime,state,now.get())?;
                            owner.install_cast_proficiency(spell, &mut owned);
                        }
                    }
                    let rune_reservation=if let Some(read)=&animate_read{
                        match read.rune.as_ref(){
                            Ok(reserved)=>Some(reserved.clone()),
                            Err(_)=>return retry_read(),
                        }
                    }else{match rune.as_ref(){
                        Some(r)=>match match &detached_reservation{
                            Some(reserved)=>reserved.clone().ok_or(()),
                            None=>rune_item_cast::reserve(&mut tx,&authority,runtime,room,content,spell,r).await.map_err(|_|()),
                        } {
                            Ok(reserved)=>Some(reserved),
                            Err(_)=>{
                                crate::gameplay_transport::command_refused(command_id,"cast_rune_reservation");
                                let vitals=super::observe_vitals(runtime,states,actor,session);
                                *guards=None;
                                Box::pin(refusal_on_live_transaction(&mut tx)).await?;
                                return Ok(NativeCastDispatch::Outcome(super::SpellCastOutcome{
                                    refusal_detail: None,disposition:SpellCastDisposition::Rejected,vitals}))
                            },
                        },
                        None=>None,
                    }};
                    let bytes=cast_occurrence_bytes(actor,session,command_id);
                    let revisions=from_memory::cast_revisions(content)?;
                    let occurrence=AbilityOccurrence::new(&cast_occurrence_id(bytes),revisions)
                        .map_err(|_|DurabilityError::Unavailable)?;
                    let decision=oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(bytes);
                    let stream=oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(content.source_digest());
                    let mut ordinal=0_u64;let mut invalid_draw=false;let mut draw=|minimum,maximum|{
                        match (oteryn_simulation_determinism::deterministic_decision_u64(&stream,decision,"spell.cast.draw",ordinal),ordinal.checked_add(1)) {
                            (Ok(value),Some(next))=>{ordinal=next;crate::spell::uniform_draw(value,minimum,maximum)},
                            _=>{invalid_draw=true;minimum},
                        }
                    };
                    let training_occurrence=BuildOccurrence::from_bytes(nonce(b"oteryn:native-cast-training:v1",actor,session,command_id,&[]))
                        .map_err(|_|DurabilityError::Unavailable)?;
                    owned.set_native_health_observations(match native_health_names.as_ref() {
                        Some(names)=>names.observations(runtime).map_err(|()|DurabilityError::Unavailable)?,
                        None=>Vec::new(),
                    });
                    // W11 only: immutable current Quest/vocation DATA for native
                    // source health callbacks; payment/cast routing is unchanged.
                    if !animate {
                        super::super::soul_war_callbacks::publish_command_source(
                            &mut CastReads::Stored(&mut tx),&authority,active,room,runtime,states,actor,now.get()).await?;
                    }
                    let mut pvp_protection=Default::default();
                    let mut refusal_detail=None;
                    // These families keep their own reads of the target in place.
                    if !animate && rereads<SPAN_REREADS && !native_companion_item_cast::direct_applicable(spell)
                        && !native_world_item_cast::applicable(spell) {
                        authority.note_missing_reads();
                    }
                    let prepared_result=if native_companion_item_cast::direct_applicable(spell) {
                        native_companion_item_cast::prepare_direct(&mut tx,owner.root,&authority,runtime,states,room,objects,content,&owned,
                            owner.spells,spell,&intent,command,occurrence,training_occurrence,now,rune.as_ref(),legacy.as_ref(),parameter.as_ref(),attack_target,&mut draw).await
                    } else if let Some(parameter)=parameter.as_ref(){
                        match named_read.as_ref().ok_or(DurabilityError::Unavailable)?.as_ref().map_err(|disposition|*disposition)
                            .and_then(|read|super::parameter_cast::qualify_named_player(read,&authority,runtime,states)) {
                            Ok(super::parameter_cast::NamedPlayerResolution::Found(target))=>ordinary_combat::prepare_named(&mut tx,owner,&authority,runtime,states,room,objects,content,owner.imported_charms,&owned,
                                owner.spells,spell,&intent,command,occurrence,training_occurrence,now,parameter,&target,&mut pvp_protection,&mut draw).await,
                            Ok(super::parameter_cast::NamedPlayerResolution::Absent(reason))=>prepare_named_failure(&mut tx,&authority,runtime,states,room,objects,content,&owned,spell,parameter,command,occurrence,training_occurrence,now,reason).await,
                            Err(disposition)=>Err(disposition),
                        }
                    } else if let Some(read)=&mut animate_read {
                        let corpse=std::mem::replace(&mut read.corpse,Err(SpellCastDisposition::NotAvailable));
                        native_companion_item_cast::prepare(&mut tx,&authority,runtime,states,room,objects,content,&owned,
                            owner.spells,spell,&intent,command,occurrence,training_occurrence,now,rune.as_ref(),&read.group,read.black,corpse,read.tiles.as_ref()).await
                    } else if native_world_item_cast::applicable(spell) {
                        native_world_item_cast::prepare(&mut tx,owner.root,&authority,runtime,states,room,objects,content,&owned,
                            owner.spells,spell,&intent,command,occurrence,training_occurrence,now,rune.as_ref(),&mut draw).await
                    } else if is_source_self(spell) && !item_spell_augments::alters_base(&owned,spell) {
                        // Simple self effects use their existing whole-player owner.
                        // The broad ordinary predicate also includes these Effects;
                        // target/area/chain spells retain the magnitude-owner route.
                        prepare_source_self_from_owners(&mut CastReads::Stored(&mut tx),owner.root,&authority,runtime,states,room,objects,content,&owned,
                            owner.spells,spell,&intent,command,occurrence,training_occurrence,now,rune.as_ref(),&mut draw).await
                    } else if ordinary_combat::applicable(spell) {
                        ordinary_combat::prepare(&mut CastReads::Stored(&mut tx),owner,&authority,runtime,states,room,objects,content,owner.imported_charms,&owned,
                            owner.spells,spell,&intent,command,occurrence,training_occurrence,now,rune.as_ref(),legacy.as_ref(),attack_target,
                            super::super::pvp_live::SpellPvp{modes:pvp_modes,reads:&pvp_reads},&mut pvp_protection,&mut refusal_detail,&mut draw).await
                    } else {
                        prepare_from_owners(&mut CastReads::Stored(&mut tx),owner.root,&authority,runtime,states,room,objects,content,owner.imported_charms,&owned,
                            owner.spells,spell,&intent,command,occurrence,training_occurrence,now,rune.as_ref(),attack_target,&mut refusal_detail,&mut draw).await
                    };
                    if let Some(missing)=authority.take_missing_reads() {
                        // Whatever the preparation answered, it answered without this read.
                        rereads+=1;
                        let named_at=named_read.as_ref().and_then(|read|read.as_ref().ok()).and_then(|read|read.position(runtime));
                        let planned_for=named_at.map_or(intent,|at|SpellCastIntent{
                            target:SpellTarget::Position(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition{
                                x:at.x,y:at.y,floor:at.floor}),..intent});
                        let mut planned=plan_reads(runtime,states,spell,&planned_for,parameter.is_some()&&named_at.is_none(),
                            actor,attack_target,now,None);
                        planned.tiles.extend(missing.tiles.into_iter().map(tile));
                        span_reads=Some(span.plan(runtime,states,objects,planned,None));
                        authority.stop_serving_tiles();
                        *guards=None;
                        continue 'span;
                    }
                    let mut prepared=match prepared_result{
                        Ok(p)=>p,Err(disposition)=>{
                        #[cfg(test)]
                        eprintln!("SEAM_EVIDENCE native_combat_prepare result={disposition:?} ordinary={}",ordinary_combat::applicable(spell));
                        if let (Some(rune),Some(legacy))=(rune.as_ref(),legacy.as_ref()) {
                            let refused=rune_item_cast::use_refusal(&mut tx,&authority,runtime,states,room,objects,spell,actor,rune,legacy,disposition,now,
                                animate_read.as_ref().and_then(|read| read.tiles.as_ref())).await;
                            if native_companion_item_cast::direct_applicable(spell) {
                                native_companion_item_cast::note_refused("answer",&(disposition,refused));
                            } else if refused==oteryn_protocol_oteryn::world_object::UseDisposition::Rejected {
                                crate::gameplay_transport::operator_event(&format!(
                                    "event=rune_cast_refused command_id={command_id} spell={} stage={disposition:?}",spell.key.as_str()));
                            }
                            *guards=None;
                            if animate_read.as_ref().is_none_or(|read| read.tiles.is_none()){
                                Box::pin(refusal_on_live_transaction(&mut tx)).await?;
                            }
                            return Ok(NativeCastDispatch::RuneRefused(refused));
                        }
                        let vitals=super::observe_vitals(runtime,states,actor,session);
                        *guards=None;
                        if animate_read.as_ref().is_none_or(|read| read.tiles.is_none()){
                            Box::pin(refusal_on_live_transaction(&mut tx)).await?;
                        }
                        return Ok(NativeCastDispatch::Outcome(super::SpellCastOutcome{refusal_detail,disposition,vitals}))
                    }
                    };
                    if invalid_draw{return Err(DurabilityError::Unavailable);}
                    prepared.leech_inputs=item_spell_augments::leech_projection::capture(
                        runtime,states,owner.imported_charms,&prepared.batch,prepared.item_spell_leech,
                        prepared.magnitude.as_deref(),&stream,decision).map_err(|_|DurabilityError::Unavailable)?;
                    let talisman=match animate_read.as_mut() {
                        Some(read)=>read.talisman.take().ok_or(DurabilityError::Unavailable)?,
                        None=>detached_talisman.take().ok_or(DurabilityError::Unavailable)??,
                    };
                    if keeps {kept_talisman=Some(talisman.clone());}
                    let bounty_leech=crate::gameplay_transport::task_board::bounty_talisman::apply_spell_bonuses_with_leech(
                        runtime,&mut prepared.batch,&talisman,&stream,decision,&mut prepared.leech_inputs,
                        (states,prepared.magnitude.as_deref_mut())).ok_or(DurabilityError::Unavailable)?;
                    if let Some(reserved)=rune_reservation.as_ref(){
                        if !animate {
                            item_tx::check_rune_reservation(&authority,reserved)
                                .map_err(|_|DurabilityError::Unavailable)?;
                        }
                        if !runtime.is_tibiadrome(actor) {
                            prepared.equipment=rune_item_cast::equipment_successor(&prepared.equipment,reserved.consumption())
                                .map_err(|_|DurabilityError::Unavailable)?;
                        }
                    }
                    let mut request=source_cost_request(&prepared,spell).map_err(|_|DurabilityError::Unavailable)?;
                    if let Some(reserved)=rune_reservation && !runtime.is_tibiadrome(actor) {
                        request.operations.push(crate::durability::spell_items_abi::SpellItemOperation::ConsumeInventory(
                            reserved.consumption().clone()));
                    }
                    if !animate {
                        ordinary_field_items::append_creations(&mut tx,&authority,owner.root,runtime,room,objects,content,&mut prepared,&mut request).await
                            .map_err(|_|DurabilityError::Unavailable)?;
                    }
                    prepared.prepare_outgoing_charms(runtime,states,content,owner.imported_charms,&talisman)
                        .map_err(|_|DurabilityError::Unavailable)?;
                    *pending=Some(PendingNativeCast{actor,session,intent,rune,legacy:legacy.clone(),parameter:parameter.clone(),fence,prepared,owned:owned.clone(),request,bounty_leech,pvp_protection,expired_spell_equipment:Vec::new()});
                }
                let attempt=pending.as_mut().ok_or(DurabilityError::Unavailable)?;
                // Current actor facts never come from historical cost/training rows.
                if attempt.prepared.before!=*states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?{
                    return Err(DurabilityError::Unavailable);
                }
                attempt.prepared.stage_installation(runtime,states,&attempt.bounty_leech).map_err(|_|DurabilityError::Unavailable)?;
                let reconnect=match &mut animate_read{
                    Some(read)=>read.reconnect.take(),
                    None=>detached_reconnect.take(),
                };
                // An unchanged qualified tile under the same pinned map and transaction
                // keeps its Item rows locked. Ordinary spell footprints still reread.
                let mut original_tiles_current=true;
                for (position,expected) in &attempt.prepared.tile_facts {
                    let corpse_target=attempt.prepared.corpse_companion.as_ref().map(|companion|companion.target);
                    if let (Some(tiles),Some(target))=(animate_read.as_ref().and_then(|read|read.tiles.as_ref()),corpse_target){
                        original_tiles_current &= tiles.flags_for_cast(*position,target)==Ok(*expected);
                    } else if corpse_target!=Some(*position)
                        && !matches!(read_tile(&mut tx,&authority,room,runtime,objects,*position).await,Ok(actual) if actual==*expected) {
                        original_tiles_current=false;
                    }
                }
                let original_party_current=if let Some(party)=attempt.prepared.party.as_ref(){
                    match crate::durability::world_party::read_world_party_in_transaction(&mut tx,&authority).await{
                        Ok(current)=>party.matches_current_world(&current)&&party.validate_physical(runtime,states).is_ok(),
                        Err(_)=>false,
                    }
                }else{true};
                let companion_current=if let (Some(companion),Some(read))=(attempt.prepared.corpse_companion.as_ref(),&animate_read){
                    let before=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                    read.group==companion.group
                        && native_companion_item_cast::current_restrictions(&read.group,read.black,&owned,before,owner.owner_now())
                            .is_ok_and(|current| current==companion.restrictions && companion.spawn.validate_current(runtime,&current).is_ok())
                }else{true};
                let direct_current=if let Some(companion)=attempt.prepared.direct_companion.as_ref(){
                    match native_companion_item_cast::read_current_direct_restrictions(&mut tx,owner.root,&authority,runtime,states,&owned,owner.owner_now(),spell).await {
                        Ok(current)=>current==companion.restrictions && companion.reservation.validate_current(runtime,&current).is_ok(),
                        Err(_)=>false,
                    }
                }else{true};
                let rune_current=if let (Some(_), Some(rune))=(attempt.legacy.as_ref(), attempt.rune.as_ref()) {
                    let held;
                    let reservation=if let Some(read)=&animate_read{
                        read.rune.as_ref().ok()
                    }else if let Some(reserved)=&detached_reservation{
                        reserved.as_ref()
                    }else{
                        held=rune_item_cast::reserve(&mut tx,&authority,runtime,room,content,spell,rune).await.ok();
                        held.as_ref()
                    };
                    reservation.is_some_and(|reservation|runtime.is_tibiadrome(actor) || attempt.request.operations.iter().any(|operation|
                        matches!(operation,crate::durability::spell_items_abi::SpellItemOperation::ConsumeInventory(source)
                            if source==reservation.consumption())))
                }else{true};
                let harm=super::super::pvp_live::plan_spell_harm(
                    &mut CastReads::Stored(&mut tx),owner,&authority,runtime,states,room,objects,
                    &attempt.prepared.batch,&mut attempt.prepared.installation.as_mut().ok_or(DurabilityError::Unavailable)?.player,
                    super::super::pvp_live::SpellPvp{modes:pvp_modes,reads:&pvp_reads},attempt.request.operations.iter().any(|operation|matches!(operation,
                        crate::durability::spell_items_abi::SpellItemOperation::MintGround{definition,..}
                        if definition.field_class!=crate::durability::spell_items_abi::SpellFieldClass::NotField))).await;
                let drome_items_current=attempt.request.operations.is_empty()
                    || owner.drome_item_changes_allowed(runtime,actor,attempt.prepared.tile_facts.keys().copied());
                let verdict=(if skull_allows && drome_items_current && harm.is_ok() && original_tiles_current && original_party_current && companion_current && direct_current && rune_current {
                    attempt.prepared.validate_new_write(runtime,states,&owned,&attempt.owned,spell,
                        owner.owner_now().get(),reconnect.as_ref())
                } else { Err(Error::SnapshotChanged) }).is_ok();
                (verdict, harm)
            };
            };
            // Release after S: the COMMIT and the post-commit transaction hold only the lane.
            authority.stop_serving_tiles();
            *guards=None;
            let attempt=pending.as_ref().ok_or(DurabilityError::Unavailable)?;
            // The last checks ask only the database, and the harm writes nothing but rows of this
            // transaction. The verdict covers them, and the writer below rolls all of it back.
            // A statement that failed leaves the span as an error with the attempt retained:
            // no later statement runs on its transaction.
            let mut charge_writes=None;
            if !verdict {
                // The span's reads fold a failed statement into their refusal.
                Box::pin(refusal_on_live_transaction(&mut tx)).await?;
            } else if field_policy_is_current(&mut tx,owner.root,&authority,attempt.prepared.field_policy_revision.as_deref()).await?
                && native_world_item_cast::carried_target_is_current(&mut tx,&authority,content,attempt.prepared.carried_target.as_ref()).await?
                && let Ok(harm)=harm {
                harmed = !harm.is_empty();
                charge_writes=match super::super::pvp_live::write_spell_harm(
                    &mut tx,owner,&authority,command,&harm,&attempt.pvp_protection).await {
                    Ok(writes)=>Some(writes),
                    Err(super::super::pvp_live::PvpRefusal::Illegal)=>None,
                    Err(super::super::pvp_live::PvpRefusal::Unavailable(_))=>return Err(DurabilityError::Unavailable),
                };
            }
            let verdict=if charge_writes.is_some() {Ok(())} else {
                Err(item_tx::SpellItemError::Rejected(NATIVE_NEW_WRITE_REFUSED))
            };
            let items=match item_tx::apply_spell_items_in_transaction_guarded(&mut tx,&authority,&attempt.request,verdict,&crate::gameplay_transport::world_required_field_guard::player_origin(&owner.required_capabilities)).await {
                Ok(items)=>items,
                Err(item_tx::SpellItemError::Rejected(NATIVE_NEW_WRITE_REFUSED) | item_tx::SpellItemError::FieldCapabilityRefused)=>{
                    // The writer holds the exact-command lock and found no historical receipt.
                    // Only a successful rollback proves this attempt cannot later COMMIT.
                    tx.rollback().await.map_err(|_|DurabilityError::Unavailable)?;
                    let mut runtime=owner.runtime.lock().await;
                    let mut states=owner.states.spell_states.lock().await;
                    if let Some(companion)=attempt.prepared.direct_companion.as_ref(){
                        companion.reservation.rollback_physical(&mut runtime).map_err(|_|DurabilityError::Unavailable)?;
                    }
                    if let Some(companion)=attempt.prepared.corpse_companion.as_ref(){
                        companion.spawn.rollback_physical(&mut runtime).map_err(|_|DurabilityError::Unavailable)?;
                    }
                    if let Some(installation)=attempt.prepared.installation.as_ref(){
                        runtime.release_definitely_uncommitted_spell_batch(&installation.physical)
                            .map_err(|_|DurabilityError::Unavailable)?;
                    }
                    if let Some(presentation)=attempt.prepared.presentation.as_ref(){
                        states.presentations.as_mut().ok_or(DurabilityError::Unavailable)?
                            .release_definitely_uncommitted(presentation);
                    }
                    *pending=None;
                    crate::gameplay_transport::command_refused(command_id,
                        if legacy.is_some() {"cast_rune_write_refused"} else {"cast_write_refused"});
                    return Ok(NativeCastDispatch::Outcome(super::SpellCastOutcome{
                        refusal_detail: None,
                        disposition:SpellCastDisposition::Rejected,
                        vitals:super::observe_vitals(&runtime,&states,actor,session)}));
                }
                Err(_)=>return Err(DurabilityError::Unavailable),
            };
            let historical=matches!(items,SpellItemTransactionOutcome::AlreadyCommitted(_));
            let attempt=pending.take().ok_or(DurabilityError::Unavailable)?;
            let mut window=permit.open_commit_window(attempt,UnresolvedSpellCommit::park_native);
            // A historical outcome is marked before any fallible follow-up, so each later
            // failure parks the attempt and keeps the lane fenced. Before a COMMIT is attempted
            // a new write's failure reclaims the attempt into the marker instead.
            if historical{window.mark_already_committed();}
            let follow_ups=async{
                let attempt=window.attempt();
                let private_result=if let Some(parameter)=attempt.parameter.as_ref(){
                    let binding:Value=serde_json::from_slice(&attempt.prepared.batch.binding).map_err(|_|DurabilityError::InvalidStoredState)?;
                    let bytes:Vec<u8>=serde_json::from_value(binding["parameter_result"].clone()).map_err(|_|DurabilityError::InvalidStoredState)?;
                    let result=decode_parameter_spell_cast_result(&bytes).map_err(|_|DurabilityError::InvalidStoredState)?;
                    crate::durability::spell_parameter_result::write_parameter_result_in_transaction(&mut tx,&authority,&attempt.request.spell,parameter,&result,Some(attempt.request.transaction_id)).await.map_err(|_|DurabilityError::Unavailable)?;
                    Some(result)
                }else{None};
                let formula=content.training_formula().ok_or(DurabilityError::Unavailable)?;
                let training=if let Some(request)=attempt.prepared.training_request(){
                    Some(crate::durability::character_build::prepare_character_build_in_transaction(owner.root,&mut tx,
                        owner.character,owner.holder,attempt.fence,request.clone(),formula).await.map_err(|_|DurabilityError::Unavailable)?)
                }else{None};
                Ok::<_,DurabilityError>((private_result,training))
            }.await;
            let (private_result,training)=match follow_ups{
                Ok(follow_ups)=>follow_ups,
                Err(error)=>{
                    if !historical && let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                    return Err(error);
                }
            };
            let committed=match items{
                SpellItemTransactionOutcome::Applied(items)=>{
                    let staged=async{
                        let mut expired_spell_equipment=Vec::new();
                        for write in charge_writes.ok_or(DurabilityError::InvalidStoredState)? {
                            if let Some(session)=write.apply(&mut tx,content.source_digest()).await? {
                                expired_spell_equipment.push(session);
                            }
                        }
                        window.attempt_mut().expired_spell_equipment=expired_spell_equipment;
                        let attempt=window.attempt();
                        let companion=if let Some(companion)=attempt.prepared.corpse_companion.as_ref(){
                            Some(item_tx::record_companion_acquisition_in_transaction(&mut tx,&authority,&attempt.request,&companion.spawn)
                                .await.map_err(|_|DurabilityError::Unavailable)?)
                        }else{None};
                        if attempt.prepared.direct_companion.is_some(){
                            if companion.is_some(){return Err(DurabilityError::InvalidStoredState);}
                            let direct=item_tx::record_prepared_direct_companion_acquisition_in_transaction(&mut tx,&authority,&attempt.request)
                                .await.map_err(|_|DurabilityError::Unavailable)?;
                            item_tx::stage_spell_owner_commit_with_direct(&mut tx,&authority,items,direct,deadline).await
                        } else {
                            item_tx::stage_spell_owner_commit(&mut tx,&authority,items,companion,None,deadline).await
                        }.map_err(|_|DurabilityError::Unavailable)
                    }.await;
                    let prepared=match staged{
                        Ok(prepared)=>prepared,
                        Err(error)=>{
                            if let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                            return Err(error);
                        }
                    };
                    #[cfg(test)]
                    if legacy.is_some() && super::super::rune_use_bridge::test_faults::take(
                        super::super::rune_use_bridge::test_faults::Point::BeforeCommit) {
                        // Every real SQL write ran. A proven rollback retains the original
                        // prepared attempt for retry and cannot install any runtime effect.
                        tx.into_inner().rollback().await.map_err(|_|DurabilityError::Unavailable)?;
                        if let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                        return Err(DurabilityError::Unavailable);
                    }
                    match crate::durability::spell_owner_commit::commit_spell_owner_transaction(tx.into_inner(),prepared,&mut window).await {
                        Ok(committed)=>(committed,window),
                        Err(error)=>{
                            // Proven uncommitted: the attempt goes back to the marker. Otherwise
                            // the window parks it.
                            if let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                            return Err(error);
                        }
                    }
                }
                SpellItemTransactionOutcome::AlreadyCommitted(items)=>{
                    // From here every early return parks the attempt through the window's Drop.
                    let corpse=window.attempt().prepared.corpse_companion.is_some();
                    let direct=window.attempt().prepared.direct_companion.is_some();
                    let companion=if corpse{
                        item_tx::reconcile_committed_companion_acquisition_in_transaction(&mut tx,&authority,window.attempt().request.transaction_id)
                            .await.map_err(|_|DurabilityError::Unavailable)?
                    }else{None};
                    let committed=if direct{
                        if companion.is_some(){return Err(DurabilityError::InvalidStoredState);}
                        let direct=item_tx::reconcile_committed_direct_companion_acquisition_in_transaction(&mut tx,&authority,&window.attempt().request)
                            .await.map_err(|_|DurabilityError::Unavailable)?.ok_or(DurabilityError::InvalidStoredState)?;
                        item_tx::reconcile_spell_owner_commit_with_direct_in_transaction(&mut tx,&authority,items,direct).await
                    } else {
                        item_tx::reconcile_spell_owner_commit_in_transaction(&mut tx,&authority,items,companion).await
                    }.map_err(|_|DurabilityError::Unavailable)?;
                    drop(tx);
                    (committed,window)
                }
            };
            let (committed,window)=committed;
            #[cfg(test)]
            if legacy.is_some() && super::super::rune_use_bridge::test_faults::take(
                super::super::rune_use_bridge::test_faults::Point::AfterCommit) {
                return Err(DurabilityError::Unavailable);
            }
            let receipt=training.map(|p|p.after_commit(&committed)).transpose().map_err(|_|DurabilityError::InvalidStoredState)?;
            let receipt=receipt.as_ref().map(|r|match r{
                crate::durability::character_build::BuildCommitOutcome::Committed(r)|
                crate::durability::character_build::BuildCommitOutcome::AlreadyCommitted(r)=>r});
            // Re-read current real equipment/account projections after joined training may have
            // advanced the root. The original formula roll is retained, never evaluated again.
            // The post-commit transaction holds only the lane; its rollback releases read locks
            // and cannot retract the already observed source COMMIT.
            let mut fresh=item_tx::begin_spell_owner_transaction(holder,deadline).await?;
            let fresh_authority=item_tx::assert_spell_item_authority_in_transaction(&mut fresh,window.permit(),owner.root,
                owner.character,owner.holder,&item_fence,command,content.source_digest()).await
                .map_err(|_|DurabilityError::Unavailable)?;
            let fresh_reconnect=crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(
                &mut fresh,&fresh_authority,&window.attempt().fence,&item_fence).await?;
            let current_read=super::super::spell_access_facts::read_owned_cast_facts_in_transaction(&mut fresh,owner.root,
                owner.character,owner.holder,&item_fence,command,active).await.map_err(|_|DurabilityError::Unavailable)?;
            drop(fresh);
            let (mut runtime,mut states,animate_attack)=if animate{
                let (runtime,states,attack)=animate_publication_guards(owner).await;
                (runtime,states,Some(attack))
            }else{
                let runtime=owner.runtime.lock().await;
                let states=owner.states.spell_states.lock().await;
                (runtime,states,None)
            };
            // Phase 1: every fallible check borrows the attempt; nothing moves.
            let checked={
                let state=states.get(&runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                if animate && !states.current_cooldown_transport(actor,session,item_fence.connection_generation.get()) {
                    return Err(DurabilityError::Unavailable);
                }
                let mut current_owned=super::super::spell_access_facts::qualify_owned_cast_read(&current_read,command,&item_fence,
                    &runtime,actor,state,active,*access,owner.owner_now().get()).map_err(|_|DurabilityError::Unavailable)?;
                owner.install_cast_proficiency(spell, &mut current_owned);
                window.attempt().prepared.check_commit(&runtime,&states,&current_owned,receipt,committed.companion(),
                    committed.direct_companion(),fresh_reconnect.as_ref()).map_err(|_|DurabilityError::Unavailable)?
            };
            if !harmed && window.attempt().writes_only_its_receipt()
                && let (Some(talisman),Some(promoted))=(kept_talisman,detached_promotion) {
                owner.states.owner_copies.install_cast(note,current_read,(promoted,talisman),detached_skull_clear);
                owner.states.owner_copies.keep_after_command(session);
            }
            // Kill recording's only await comes before the window gives up the attempt, so a
            // cancellation here still parks it and the resolver installs and records again.
            let mut attack=match animate_attack{
                Some(attack)=>attack,
                None=>owner.states.attack.lock().await,
            };
            // Prepare hit metadata before the physical install; this last fallible span
            // still borrows the retained original attempt, including the exact Rune use.
            let (attempt,batch)={
                let mut cache=attack.kills().1.lock().map_err(|_|DurabilityError::Unavailable)?;
                use super::super::quest_hits::queue::{DamageTarget, damage_effects, direct_damage_target};
                let effects=&window.attempt().prepared.batch().effects;
                let rune=if window.attempt().rune.is_some() {
                    match spell.carrier {
                        crate::spell::Carrier::Rune {item,..}=>content.item_policy_for_source_id(item)
                            .and_then(|policy|direct_damage_target(effects).map(|target|
                                (target,policy.record().production_definition.production_key.as_str()))),
                        _=>None,
                    }
                } else {None};
                let mut targets=Vec::new();
                let raid_armed=cache.hits.wants_raid_damage(actor,session);
                for effect in damage_effects(effects).filter(|_| rune.is_some() || raid_armed) {
                    let direct=rune.filter(|(target,_)|*target==(effect.target,effect.sub_ordinal))
                        .map(|(_,item)|item);
                    if direct.is_none() && !(raid_armed && runtime.live_quest_raid_source(effect.target).ok().flatten().is_some()) {
                        continue;
                    }
                    let Ok(snapshot)=runtime.companion_snapshot(effect.target) else {continue;};
                    targets.try_reserve(1).map_err(|_|DurabilityError::Unavailable)?;
                    targets.push((effect.target,effect.sub_ordinal,snapshot.state.policy,direct));
                }
                let mut sources=Vec::new();
                sources.try_reserve_exact(targets.len()).map_err(|_|DurabilityError::Unavailable)?;
                sources.extend(targets.iter().map(|(actor,ordinal,policy,item)|DamageTarget {
                    actor:*actor,ordinal:*ordinal,creature:&policy.definition_key,
                    item:item.unwrap_or(""),spell:item.map(|_|spell.key.as_str()),
                }));
                let mut hits=if sources.is_empty() {
                    None
                } else {
                    Some(cache.hits.prepare(&runtime,actor,command,&sources).map_err(|_|DurabilityError::Unavailable)?)
                };
                if reconcile_only && window.attempt().legacy.is_some() {
                    // The original USE already has a proven commit. Its former
                    // stream cannot publish the reply after owner reconciliation.
                    owner.states.command_ingress.complete_item_use(
                        command, oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
                    ).ok_or(DurabilityError::Unavailable)?;
                }
                // Phase 2: no awaited work, allocation, new random draw or fallible branch.
                let mut attempt=window.install();
                let batch=attempt.prepared.install_commit(&mut runtime,&mut states,checked,committed.companion(),committed.direct_companion());
                if batch.applied && let Some(hits)=hits.as_mut().filter(|hits|hits.is_armed()) {
                    for source in &sources {
                        if batch.effects.iter().any(|effect|effect.target==source.actor && effect.sub_ordinal==source.ordinal
                            && effect.health.is_some_and(|health|health.committed_health_loss().is_some()))
                            && let Ok(Some(witness))=runtime.borrow_exact_actor_commit()
                                .committed_quest_hit_for_bound_attacker(source.actor,actor,command,source.ordinal,hits.includes_raid()) {
                            hits.capture(witness,source);
                        }
                    }
                }
                (attempt,batch)
            };
            if batch.applied {
                states.analyser.supplies(actor,session,&attempt.request.operations);
                // A conjure or reagent spell changed the backpack; rune USE refreshes its own view.
                if attempt.rune.is_none() && !attempt.request.operations.is_empty() {
                    owner.states.tutorial_sessions.inventory_changed(session);
                }
                for session in attempt.expired_spell_equipment {
                    owner.states.tutorial_sessions.inventory_changed(session);
                    owner.worn_item_used_up(session);
                }
            }
            owner.record_installed_cast((&mut *runtime,&mut *states,&mut *attack),spell,&attempt.prepared,&batch);
            drop(attack);
            let disposition=private_result.as_ref().map_or(SpellCastDisposition::Cast,|r|r.disposition);
            **parameter_output=private_result;
            Ok(NativeCastDispatch::Outcome(super::SpellCastOutcome{refusal_detail: None,disposition,
                vitals:super::observe_vitals(&runtime,&states,actor,session)}))
        })).await;
        let (_, _, writer, guards, _, _) = context;
        drop(guards);
        let mut states = self.states.spell_states.lock().await;
        let (leftover, parked) = writer.finish();
        super::PendingSpellMarker::settle(
            &mut states.pending_native,
            actor,
            session,
            command,
            marker_intent,
            leftover,
            parked,
        );
        drop(states);
        // Quest credit for the hits of this cast settles behind its result, with its kills.
        match result {
            Ok(result) => result,
            Err(error) => caller.keep_pending(
                "cast_pass",
                crate::gameplay_transport::durability_error_token(&error),
            ),
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::durability::spell_owner_commit::SpellLane;
    use crate::foundation::{ChannelId, WorldId};
    fn p(x: i32, y: i32) -> TilePosition {
        TilePosition { x, y, floor: 7 }
    }

    fn identity(last: u8) -> [u8; 16] {
        [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, last]
    }

    fn lane() -> SpellLane {
        SpellLane::new(
            WorldId::decode(&identity(9)).unwrap(),
            ChannelId::decode(&identity(41)).unwrap(),
        )
    }

    fn marker(lane: &SpellLane) -> ParkedMarker {
        ParkedMarker {
            kind: ParkedMarkerKind::Native,
            actor: ExactActorRef::transport_fixture(
                lane.world_id(),
                // W02: this existing spell marker fixture remains a Channel.
                lane.channel_id().unwrap(),
            ),
            session: GameSessionId::decode(&identity(22)).unwrap(),
        }
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(future)
    }

    /// The attempt a fenced lane yields to its next resolution.
    async fn parked(lane: &SpellLane) -> Option<UnresolvedSpellCommit> {
        let unresolved = lane.acquire().await.err()?;
        let (_permit, attempt) = unresolved.into_resolution();
        Some(*attempt.downcast::<UnresolvedSpellCommit>().unwrap())
    }

    #[test]
    fn a_resolution_cancelled_at_an_await_keeps_the_lane_fenced_on_the_marker() {
        block_on(async {
            let lane = lane();
            let marker = marker(&lane);
            let resolution = async {
                let mut fence = ResolutionFence {
                    permit: Some(lane.acquire().await.ok().unwrap()),
                    marker: Some(marker),
                };
                let _lane = fence.permit();
                // The access refresh or a writer await that never completes before the cancel.
                std::future::pending::<()>().await;
                fence.finish()
            };
            let cancelled =
                tokio::time::timeout(std::time::Duration::from_millis(1), resolution).await;
            assert!(cancelled.is_err());
            let Some(UnresolvedSpellCommit::InMarker(kept)) = parked(&lane).await else {
                unreachable!("a cancelled resolution parks its marker")
            };
            assert_eq!(kept, marker);
            assert!(lane.acquire().await.is_ok());
        });
    }

    #[test]
    fn a_finished_resolution_leaves_the_lane_open_and_a_parked_attempt_wins_over_the_marker() {
        block_on(async {
            let lane = lane();
            let marker = marker(&lane);
            let fence = ResolutionFence {
                permit: Some(lane.acquire().await.ok().unwrap()),
                marker: Some(marker),
            };
            drop(fence.finish());
            assert!(lane.acquire().await.is_ok());

            let mut fence = ResolutionFence {
                permit: Some(lane.acquire().await.ok().unwrap()),
                marker: Some(marker),
            };
            let mut other = marker;
            other.kind = ParkedMarkerKind::Familiar;
            fence
                .permit()
                .open_commit_window(other, UnresolvedSpellCommit::park_marker)
                .park();
            drop(fence);
            let Some(UnresolvedSpellCommit::InMarker(kept)) = parked(&lane).await else {
                unreachable!("the writer's own park stays")
            };
            assert_eq!(kept, other);
        });
    }
    #[test]
    fn rune_instance_and_revision_are_part_of_original_command_binding() {
        let intent = SpellCastIntent {
            spell: std::num::NonZeroU32::new(1).unwrap(),
            target: SpellTarget::None,
            aim_at_target: false,
        };
        let rune = ItemSpellCastIntent {
            target_item: None,
            intent,
            rune_item_instance: [7; 16],
            expected_state_revision: 1,
        };
        let original = source_cast_intent(&intent, Some(&rune));
        let mut changed = rune;
        changed.expected_state_revision += 1;
        assert_ne!(original, source_cast_intent(&intent, Some(&changed)));
        changed = rune;
        changed.rune_item_instance[0] += 1;
        assert_ne!(original, source_cast_intent(&intent, Some(&changed)));
        assert_ne!(original, source_cast_intent(&intent, None));
        assert_eq!(source_cast_intent(&intent, None), source_intent(&intent));
    }
    #[test]
    fn named_parameter_binding_preserves_original_query_and_separates_rune_and_v1() {
        let intent = SpellCastIntent {
            spell: std::num::NonZeroU32::new(1).unwrap(),
            target: SpellTarget::None,
            aim_at_target: false,
        };
        let p = ParameterSpellCastIntent {
            intent,
            parameter: Some("Al D~".into()),
        };
        let original = source_original_intent(&intent, None, Some(&p)).unwrap();
        let mut other = p.clone();
        other.parameter = Some("Al Dric".into());
        assert_ne!(
            original,
            source_original_intent(&intent, None, Some(&other)).unwrap()
        );
        assert_ne!(
            original,
            source_original_intent(&intent, None, None).unwrap()
        );
        let rune = ItemSpellCastIntent {
            target_item: None,
            intent,
            rune_item_instance: [7; 16],
            expected_state_revision: 1,
        };
        assert!(source_original_intent(&intent, Some(&rune), Some(&p)).is_err());
        let mut forged = p.clone();
        forged.intent.target = SpellTarget::AttackTarget;
        assert!(source_parameter_intent(&forged.intent, &forged).is_err());
        assert!(source_parameter_intent(&intent, &forged).is_err());
    }
    #[test]
    fn source_sight_excludes_endpoints_and_wraps_equal_diagonal() {
        assert!(sight_steps(p(0, 0), p(1, 1)).unwrap().is_empty());
        assert_eq!(
            sight_steps(p(0, 0), p(4, 0)).unwrap(),
            vec![(p(1, 0), false), (p(2, 0), false), (p(3, 0), false)]
        );
        assert_eq!(
            sight_steps(p(0, 0), p(4, 4))
                .unwrap()
                .iter()
                .map(|x| x.0)
                .collect::<Vec<_>>(),
            vec![p(1, 1), p(2, 2), p(3, 3)]
        );
        assert_eq!(
            sight_steps(p(4, 0), p(0, 4))
                .unwrap()
                .iter()
                .map(|x| x.0)
                .collect::<Vec<_>>(),
            vec![p(1, 3), p(2, 2), p(3, 1)]
        );
        assert!(sight_steps(p(0, 0), p(65, 0)).is_err());
    }
    fn named<'a>(book: &'a SpellBook, name: &str) -> &'a SpellDefinition {
        (1..=book.source_len())
            .filter_map(|i| {
                book.source_indexed(std::num::NonZeroU32::new(u32::try_from(i).unwrap()).unwrap())
            })
            .map(|(spell, _)| spell)
            .find(|spell| spell.name == name)
            .unwrap()
    }
    /// LOOP-PROGRESS-1 (Codex P2): a druid's party heal captures the qualified source party
    /// facts that its committed heal credit requires; druid damage or haste captures none.
    #[test]
    fn druid_party_heal_captures_source_party_facts() {
        let manifest = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../apps/game-server"
        ))
        .join("../../content/spells.manifest.json");
        let input =
            crate::content::native_gameplay::NativeGameplayInput::from_manifest(&manifest).unwrap();
        let catalog =
            crate::spell::executable_catalog::compile(&input.catalog.bytes, &input.catalog.sha256)
                .unwrap();
        let selections = crate::spell::executable_catalog::compile_source_selection(
            &input.source_selection.bytes,
            &input.source_selection.sha256,
            &catalog,
        )
        .unwrap();
        let book = catalog
            .into_spell_book_with_selections(&selections)
            .unwrap();
        for name in ["Heal Friend", "Mass Healing"] {
            let spell = named(&book, name);
            assert!(
                spell.vocations.contains(&crate::spell::Vocation::Druid),
                "{name}"
            );
            assert!(!spell.aggressive, "{name}");
            assert!(may_heal_player(spell), "{name} must capture party facts");
        }
        assert!(super::super::parameter_cast::named_player_spell(named(
            &book,
            "Heal Friend"
        )));
        for name in ["Strong Ice Wave", "Haste"] {
            assert!(
                !may_heal_player(named(&book, name)),
                "{name} captures no party facts"
            );
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static CAST_OWNER_LOCK_WAIT: std::sync::Arc<tokio::sync::Notify>;
    pub(in crate::gameplay_transport) static SPELL_LANE_WAIT: std::sync::Arc<tokio::sync::Notify>;
}

#[cfg(test)]
pub(in crate::gameplay_transport) async fn check_cast_owner_lock_wait<T>(
    root: &crate::durability::DurabilityRoot,
    guard: tokio::sync::MutexGuard<'_, impl Sized>,
    cast: impl std::future::Future<Output = T>,
) -> Result<T, Box<dyn std::error::Error>> {
    CAST_OWNER_LOCK_WAIT
        .scope(std::sync::Arc::new(tokio::sync::Notify::new()), async {
            let mut cast = std::pin::pin!(cast);
            let wait =
                CAST_OWNER_LOCK_WAIT.with(|notify| std::sync::Arc::clone(notify).notified_owned());
            tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, async {
                tokio::select! {
                    biased;
                    _ = &mut cast => Err("cast ended before reaching its owner lock"),
                    () = wait => Ok(()),
                }
            })
            .await??;
            assert!(
                root.is_ready(),
                "cast took the sole holder before its owner lock"
            );
            drop(guard);
            tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, cast)
                .await
                .map_err(|_| "cast stalled after owner lock release".into())
        })
        .await
}
