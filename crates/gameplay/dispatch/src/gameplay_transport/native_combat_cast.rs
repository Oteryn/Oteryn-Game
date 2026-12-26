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
use super::super::rune_use_bridge::LegacyRuneUse;
#[cfg(test)]
use super::commit_owner_batch;
#[cfg(test)]
use super::{ChannelSpellStates, stage_player_batch};
#[cfg(test)]
use crate::ability::AbilityOccurrence;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
use crate::durability::character_authority::CharacterAuthorityError;
#[cfg(test)]
use crate::durability::character_build::BuildOccurrence;
use crate::durability::spell_owner_commit::{SpellLanePermit, UnresolvedLane};
#[cfg(test)]
use crate::foundation::{ChannelRuntimeV1, CharacterId, MovementLocalPosition};
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::spell::SpellDefinition;
#[cfg(test)]
use crate::spell::cast::PlayerSpellState;
#[cfg(test)]
use crate::spell::chain::TilePosition;
use crate::spell::combat_batch::CombatBatchReceipt;
#[cfg(test)]
use crate::spell::combat_batch::{Error, OwnerCombatBatch};
#[cfg(test)]
use crate::spell::formula::FormulaInputs;
#[cfg(test)]
use crate::spell::native::{Facts, Plan};
#[cfg(test)]
use crate::spell::native_combat::NativeTargetFact;
#[cfg(test)]
use crate::spell::native_combat::{
    Direction, ElementalStance, NativeCombatFacts, NativeCombatPlan, TargetKind,
};
#[cfg(test)]
use crate::spell::owned_cast_facts::OwnedCastFacts;
#[cfg(test)]
use crate::spell::owned_cast_facts::OwnedFactsError;
#[cfg(test)]
use crate::spell::{Execution, OperationalCastFacts, SpellBook};
use crate::world_runtime::LocalObjectRuntime;
#[cfg(test)]
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
#[cfg(test)]
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_v2::{ParameterSpellCastIntent, ParameterSpellCastResult};
#[cfg(test)]
use oteryn_simulation_determinism::SemanticTimeMicros;
#[path = "native_companion_item_cast.rs"]
mod native_companion_item_cast;

#[path = "native_combat_cast/cast_reads.rs"]
mod cast_reads;
#[path = "native_world_item_cast.rs"]
mod native_world_item_cast;
#[path = "ordinary_field_items.rs"]
mod ordinary_field_items;
#[path = "rune_item_cast.rs"]
pub(super) mod rune_item_cast;
pub(in crate::gameplay_transport) use cast_reads::CastReads;
#[path = "native_combat_cast/from_memory.rs"]
mod from_memory;
pub(in crate::gameplay_transport) use from_memory::{
    CarriedRune, casts_from_the_bag, ground_in_memory,
};
#[cfg(test)]
use serde_json::{Value, json};
#[cfg(test)]
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::source_intent;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::{
    ResolutionFence, log_unresolved_spell_commit, restore_parked_native,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::{
    direction, source_cast_intent, source_original_intent, source_parameter_intent,
    wheel_stage_without_owner,
};
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::{CastCaller, ParkedMarker, ParkedMarkerKind, UnresolvedSpellCommit, dispatch_outcome_token, replay};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::{NativeCastDispatch, replay_with_rune};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::is_cast_contention;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::{cast_occurrence_bytes, cast_occurrence_id, sight_steps};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::{SPELL_LANE_WAIT, check_cast_owner_lock_wait};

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

#[path = "ordinary_combat.rs"]
pub(in crate::gameplay_transport) mod ordinary_combat;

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
        self.combat().queued_spell_lane_permit().await
    }

    pub(in crate::gameplay_transport) async fn queued_spell_lane(
        &self,
    ) -> Result<SpellLanePermit, DurabilityError> {
        self.combat().queued_spell_lane().await
    }

    async fn wait_for_spell_lane(&self, bounded: bool) -> Result<SpellLanePermit, DurabilityError> {
        self.combat().wait_for_spell_lane(bounded).await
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

#[path = "native_combat_cast/outgoing_charms.rs"]
mod outgoing_charms;

pub use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::{
    is_source_self, may_heal_player,
};

pub use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;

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

pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::{
    CheckedNativeCommit, NativeMarkerIntent, PendingNativeCast, PreparedNativeCombatCast,
};

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn reconcile_pending_native_for_control_loss<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<NativeCastDispatch> {
        self.combat()
            .reconcile_pending_native_for_control_loss(actor, session, access)
            .await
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
        self.combat()
            .cast_native_combat(actor, session, command_id, intent, access)
            .await
    }
    pub(in crate::gameplay_transport) async fn read_cast_fence_in_turn(
        &self,
        session: GameSessionId,
        waits: bool,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        CharacterAuthorityError,
    > {
        self.combat().read_cast_fence_in_turn(session, waits).await
    }
    pub(in crate::gameplay_transport) async fn settle_unreached_cast(
        &self,
        caller: CastCaller,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        self.combat()
            .settle_unreached_cast(caller, exit, error, actor, command, native)
            .await
    }
    pub(in crate::gameplay_transport) async fn settle_unreached_rune(
        &self,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
    ) -> NativeCastDispatch {
        self.combat()
            .settle_unreached_rune(exit, error, actor, session, command_id)
            .await
    }
    pub(in crate::gameplay_transport) async fn refuse_unstarted_native_cast(
        &self,
        exit: &'static str,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        self.combat()
            .refuse_unstarted_native_cast(exit, actor, command, native)
            .await
    }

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
        self.combat()
            .cast_rune_item(actor, session, command_id, rune, legacy, access)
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
        self.combat()
            .cast_named_player_parameters(actor, session, command_id, parameter, access)
            .await
    }
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn cast_native_combat_inner<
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
        self.combat()
            .cast_native_combat_inner(
                actor,
                session,
                command_id,
                intent,
                rune,
                legacy,
                parameter,
                parameter_output,
                access,
                reconcile_only,
                lane,
            )
            .await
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
