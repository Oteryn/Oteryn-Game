//! ARCH-KILL-REWARD-LOGOUT-1 §1.3: the Channel's unsettled creature kills. A lethal arm (auto
//! attack, committed cast, fired spell timer) projects the death, captures its facts under the
//! runtime lock and appends one entry; the production drain settles entries in death-admission
//! order after every channel guard is released (§1.2). Shared Task Board completion can affect
//! the next principal's talisman, so a later death cannot pass an unresolved earlier death.
//!
//! Lock order: `runtime → spell_states → attack`, then the queue's own mutex, which is never held
//! across an await. No channel guard is held while a revision slot is acquired or any durable
//! call runs, nor across a terminal release transaction.
//!
//! §1.3 release handshake: a terminal release drains earlier entries, seals its principal
//! identity `(GameSessionId, lease generation)` as `releasing` once the queue holds none, and
//! moves the mark to `committing` just before it sends the transaction. An append for a marked
//! principal is parked under the mark with the mark's phase at that moment.

use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::REWARDS;

use crate::durability::{
    DurabilityError, character_authority::CharacterAuthorityError, item_use::ItemUseError,
};
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::VecDeque;
use std::sync::Arc;
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::Mutex;

#[cfg(test)]
use tokio::sync::Mutex as AsyncMutex;

use crate::combat::{
    CapturedRewardPrincipal, CombatBestiaryOutcome, CombatDeathRewardLootError,
    CombatDeathRewardXpError, CreatureDeathBestiaryInput, CreatureDeathRewardInput,
    DurabilitySession, RewardPrincipal, animus_mastery_experience,
    check_inflight_loot_mint_capacity, loot_plan_seed, plan_creature_loot,
    settle_creature_death_rewards_with_bestiary,
    settle_creature_death_rewards_with_party_experience,
};
#[cfg(test)]
use crate::combat::{CommittedCorpseLoot, DeathGroundContext, capture_projected_death_facts};
use crate::content::character_progression_content::CHARACTER_EXPERIENCE_TABLE_LEVELS;
use crate::content::creature_reward::{CreatureRewardRow, CreatureRewardTable};
use crate::durability::bestiary_progress::{BestiaryKillOutcome, BestiaryProgressError};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::cyclopedia_tracker::TrackerKind;
#[cfg(test)]
use crate::durability::item_mint::ItemMintError;
use crate::foundation::runtime_actor_spell_types::CombatBatchReceipt;
use {
    crate::foundation::{
        ChannelRuntimeV1, CreatureDeathOccurrenceKey, ExactActorRef, GameSessionId,
    },
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

use super::attack::ChannelAttackStates;
use super::{ComposedFreshAdmission, operator_event};
#[cfg(test)]
#[allow(unused_imports)]
use list_experience::ExperienceRoute;
use list_experience::FromMemory;
use list_kill::CorpseRoute;

#[path = "boss_reward_contribution.rs"]
mod boss_reward_contribution;
#[path = "boss_reward_settlement.rs"]
pub(super) mod boss_reward_settlement;
mod late_prey;
mod list_experience;
mod list_kill;
pub(super) mod loot_notice;
mod orc_sam_backpack;
pub(super) use boss_reward_settlement::personal_death_id;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSink;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PreparedKillExperience;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::RefusedSourceDrop;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::progression_failure;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    AppendOutcome, DrainOutcome, KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX, KillReleaseMark,
    KillSettlementQueue, PendingKillSettlement, ReleaseEnd, ReleasePhase, Seal, SettleReport,
    SettleVerdict, TakeOutcome, TakenKillSettlement,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    PreparedKillLoot, apply_scheduled_loot_rate, refuse,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    SourceDropRefusalReason, TaskBoardKillRecipient,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::apply_gut_to_base_roll;
#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::credit_proficiency;
use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::freeze_experience;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::{
    BEFORE_ORDINARY_KILL_LANE, FORGE_LOOT_CHECKOUT, SOULPIT_ANIMUS_CHECKOUT, world_change_credits,
};
pub use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::{
    CorpseBind, KillRelease, KillSettle, bind_settled_corpse,
};
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::{
    KILL_REWARD_TURN, freeze_death_outfit, tracks_native_progression,
};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::{
    apply_gut_to_loot, apply_hunting_stamina_to_loot, apply_talisman_loot_bonus,
    bestiary_completion_affects_titles, boss_xp_settled, classify, daily_proficiency_points,
    record_settled_boss_rewards, release_settled_corpse, xp_retryable,
};
#[cfg(test)]
pub use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::{
    drain_session_kills, release_handshake,
};

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "unit fixtures construct valid proficiency shapes"
)]
#[path = "proficiency_kill_tests.rs"]
mod proficiency_kill_tests;

pub(super) async fn prepare_experience(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &mut PendingKillSettlement,
    rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
) -> Result<Arc<CreatureRewardRow>, CharacterProgressionError> {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::prepare_experience(
        &owner.monsters(),
        entry,
        rates,
    )
    .await
}

/// Project a committed creature death with the subscribers of this transport.
#[cfg(any(test, feature = "test-support"))]
pub fn record_creature_kill(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    sink: KillSink<'_>,
    target: crate::foundation::ExactActorRef,
    lethal: crate::combat::CapturedRewardPrincipal,
    now_ms: u64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
) {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::record_creature_kill::<
        ComposedFreshAdmission<'_, '_, '_>,
    >(runtime, sink, target, lethal, now_ms, observed_at);
}

/// Every lethal effect of a committed or replayed spell batch.
pub fn record_batch_kills(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    sink: KillSink<'_>,
    receipt: &crate::foundation::runtime_actor_spell_types::CombatBatchReceipt,
    now_ms: u64,
) {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::record_batch_kills::<
        ComposedFreshAdmission<'_, '_, '_>,
    >(runtime, sink, receipt, now_ms);
}

#[cfg(test)]
fn accept_kill(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    queue: &KillSettlementQueue,
    entry: PendingKillSettlement,
) -> AppendOutcome {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::accept_kill::<
        ComposedFreshAdmission<'_, '_, '_>,
    >(runtime, queue, entry)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The active generation's reward rows; empty without an active native gameplay pin, so
    /// every kill then refuses `no_loot_binding`.
    pub(super) fn reward_table(&self) -> &CreatureRewardTable {
        static EMPTY: std::sync::LazyLock<CreatureRewardTable> =
            std::sync::LazyLock::new(CreatureRewardTable::default);
        self.active_generation
            .and_then(|generation| generation.native_gameplay())
            .map_or(&EMPTY, |gameplay| gameplay.reward_table())
    }
    /// §1.4: record the kills of committed or replayed spell batches, under the caller's
    /// `runtime` and `spell_states` guards; `attack` is locked after them.
    pub(super) async fn record_spell_kills<'r>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    ) {
        let attack = self.states.attack.lock().await;
        self.record_spell_kills_locked(&attack, states, runtime, receipts);
    }
    /// [`Self::record_spell_kills`] under an attack-state guard the caller already holds, so a
    /// writer can take the guard before it releases its cancellation-safe attempt.
    pub(super) fn record_spell_kills_locked<'r>(
        &self,
        attack: &ChannelAttackStates,
        states: &super::actor_spell::ChannelSpellStates,
        runtime: &mut ChannelRuntimeV1,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    ) {
        let activity = attack.shared_experience_cells();
        attack
            .kills()
            .bind_kill_notices(&self.states.server_messages);
        let sink = KillSink {
            prey: Some(states),
            activity: &activity,
            queue: attack.kills(),
            rewards: self.reward_table(),
            charms: Some(self.imported_charms),
        };
        let now_ms = self.owner_now().get() / 1_000;
        for receipt in receipts {
            record_batch_kills(runtime, sink, receipt, now_ms);
        }
    }
    /// Settle earlier deaths before a Task Board or EXTRA equipment mutation can
    /// change active tasks or talisman eligibility. The returned lane closes the gap:
    /// a death appended during that gap defers the command before it can write.
    pub(super) async fn task_board_lane_after_kills(
        &self,
    ) -> super::CheckoutOutcome<Option<crate::durability::spell_owner_commit::SpellLanePermit>>
    {
        use crate::durability::{CheckoutOutcome, DurabilityError};
        let Some(principals) = self.states.attack.lock().await.kills().pending_principals() else {
            return CheckoutOutcome::Failed(DurabilityError::Unavailable);
        };
        for session in principals {
            match self.drain_kill_rewards_typed(session).await {
                Ok(DrainOutcome::Drained) => {}
                Err(busy) => return CheckoutOutcome::Busy(busy),
                Ok(DrainOutcome::Deferred) => {
                    return CheckoutOutcome::Acquired(None);
                }
            }
        }
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            CheckoutOutcome::Acquired(permit) => permit,
            CheckoutOutcome::Busy(busy) => return CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => return CheckoutOutcome::Failed(error),
        };
        if self.states.attack.lock().await.kills().has_pending() {
            return CheckoutOutcome::Acquired(None);
        }
        CheckoutOutcome::Acquired(Some(permit))
    }

    fn kill_reward_deferred(&self, stage: &str, target: Option<ExactActorRef>) -> DrainOutcome {
        self.monsters().kill_reward_deferred(stage, target)
    }

    /// Drain in death-admission order, including other principals: a shared member's
    /// bounty may be changed by any earlier kill. Each entry gets its own current
    /// fence, and no later entry passes an in-flight, parked or retrying predecessor.
    pub(super) async fn drain_kill_rewards(&self, session: GameSessionId) -> DrainOutcome {
        match self.drain_kill_rewards_typed(session).await {
            Ok(outcome) => outcome,
            Err(busy) => {
                super::flag_busy(busy);
                DrainOutcome::Deferred
            }
        }
    }

    pub(super) async fn drain_held_rewards(&self) -> usize {
        self.monsters().drain_held_rewards().await
    }

    /// The kill queue's turn in one combat refresh. Every step of a settlement takes the holder
    /// with a single attempt, which has no place in the holder order, so on a busy Channel a
    /// kill could be refused at some step in every refresh. A drain that a busy holder refused
    /// takes one place for the Channel's kill queue. The place stays over later refreshes until
    /// it was served, because the wait for a turn may be longer than one refresh; the time for
    /// the settlement ([`KILL_REWARD_TURN`]) starts only with the turn. A step refused in it
    /// waits and is tried again by itself. The turn counts once per refresh, not per kill, and
    /// one connection of the Channel takes it at a time.
    pub(super) async fn refresh_kill_rewards(&self, session: GameSessionId) {
        let kept = self
            .states
            .kill_reward_turn
            .try_lock()
            .is_ok_and(|place| place.is_some());
        if !kept {
            let (outcome, busy) =
                super::observe_parking(Box::pin(self.drain_kill_rewards(session))).await;
            if busy.is_none() || outcome == DrainOutcome::Drained {
                return;
            }
        }
        // Another connection has the turn and names its own end.
        let Ok(mut place) = self.states.kill_reward_turn.try_lock() else {
            return;
        };
        if !self.states.attack.lock().await.kills().has_pending() {
            *place = None;
            return;
        }
        if place.is_none() {
            *place = self.root.holder_place();
        }
        let Some(kept) = place.as_ref() else {
            self.kill_reward_deferred("holder_queue_full", None);
            return;
        };
        let turn_by = tokio::time::Instant::now() + super::attack::COMBAT_REFRESH;
        let settled = self
            .root
            .attend_holder_place(
                kept,
                turn_by + KILL_REWARD_TURN,
                Box::pin(self.settle_kills_in_turn(session, turn_by)),
            )
            .await;
        match settled {
            Ok(()) => *place = None,
            Err(stage) => {
                self.kill_reward_deferred(&stage, None);
            }
        }
    }

    async fn settle_kills_in_turn(
        &self,
        session: GameSessionId,
        turn_by: tokio::time::Instant,
    ) -> Result<(), std::borrow::Cow<'static, str>> {
        self.monsters().settle_kills_in_turn(session, turn_by).await
    }

    pub(super) async fn drain_committed_cast_rewards(&self, session: GameSessionId) {
        self.monsters().drain_committed_cast_rewards(session).await;
    }

    #[cfg(test)]
    pub(super) async fn with_cast_reward_holder_busy_for_test<F: std::future::Future>(
        &self,
        operation: F,
    ) -> Result<F::Output, crate::durability::DurabilityError> {
        self.monsters()
            .with_cast_reward_holder_busy_for_test(operation)
            .await
    }

    pub(super) async fn drain_kill_rewards_typed(
        &self,
        _session: GameSessionId,
    ) -> Result<DrainOutcome, crate::durability::HolderBusy> {
        if !self.drain_native_quest_hits_typed().await? {
            return Ok(self.kill_reward_deferred("native_quest_hits", None));
        }
        for _ in 0..KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            let head = self.states.attack.lock().await.kills().ordered_head();
            let head = match head {
                Ok(Some(head)) => head,
                Ok(None) => return self.reconcile_boss_achievement_queue_typed().await,
                Err(()) => return Ok(self.kill_reward_deferred("ordered_head", None)),
            };
            let principal = head.principal;
            let current = if head.boss_clock_only {
                None
            } else {
                match self.current_quest_fence_durable(principal.0).await {
                    Ok(fence) => fence,
                    Err(error) => {
                        if let Some(busy) = error.holder_busy() {
                            return Err(busy);
                        }
                        return Ok(self.kill_reward_deferred("quest_fence", None));
                    }
                }
            };
            let Some(fence) =
                current.filter(|fence| fence.character_lease_generation == principal.1)
            else {
                let queue = self.states.attack.lock().await.kills().clone();
                if let Some(entry) = queue.pending_boss_death(head.death) {
                    let permit = match self.spell_lane_permit().await {
                        Ok(permit) => permit,
                        Err(error) => {
                            return error
                                .holder_busy()
                                .map_or(Ok(self.kill_reward_deferred("boss_clock", None)), Err);
                        }
                    };
                    if !Box::pin(self.settle_boss_clock_without_rewards(&permit, &entry)).await {
                        return Ok(self.kill_reward_deferred("boss_clock", None));
                    }
                    let mut runtime = self.runtime.lock().await;
                    queue.finish_boss_clock_only(head.death);
                    release_settled_corpse(&mut runtime, &entry, SettleVerdict::Final);
                } else if head.boss_clock_only {
                    // A concurrent pass observed the same retained death already settled.
                    queue.finish_boss_clock_only(head.death);
                } else {
                    queue.discard_gone(
                        principal.0,
                        current.map(|fence| fence.character_lease_generation),
                    );
                }
                continue;
            };
            let core_head = match self.states.attack.lock().await.kills().core_head() {
                Ok(Some(core_head)) if core_head.1 == head.death => core_head,
                Ok(_) => continue,
                Err(()) => return Ok(self.kill_reward_deferred("core_head", None)),
            };
            if !self.late_prey_is_settled(core_head.1).await {
                return Ok(self.kill_reward_deferred("prey_load", Some(core_head.0)));
            }
            // The actual queued lethal owner clock bounds retained callbacks;
            // an unavailable clock never authorizes skipping a Primal prefix.
            if self.rooms().gate_monster_ai().is_some_and(|room| {
                room.pinned_activity_source_room()
                    == Some(
                        crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal,
                    )
            }) {
                let Some(cutoff) = core_head.2 else {
                    return Ok(self.kill_reward_deferred("primal_cutoff", Some(core_head.0)));
                };
                if let Err(error) = self
                    .drain_primal_core_prefix(core_head.0, cutoff.get())
                    .await
                {
                    if let Some(busy) = error.holder_busy() {
                        return Err(busy);
                    }
                    return Ok(self.kill_reward_deferred("primal_callbacks", Some(core_head.0)));
                }
            }
            // A reward is paid and shown only after the cooldowns of its death are written.
            if let Err(error) = Box::pin(self.settle_death_charges(core_head.0)).await {
                if let Some(busy) = error.holder_busy() {
                    return Err(busy);
                }
                return Ok(self.kill_reward_deferred("boss_cooldown", Some(core_head.0)));
            }
            let taken = {
                let attack = self.states.attack.lock().await;
                attack
                    .kills()
                    .discard_gone(principal.0, Some(fence.character_lease_generation));
                attack.kills().take_inner(
                    principal.0,
                    fence.character_lease_generation,
                    true,
                    Some(core_head.1),
                )
            };
            let mut taken = match taken {
                TakeOutcome::Empty => continue,
                // Crystal settles onDeath and the reward on the death itself:
                // a held source death task is driven here, then retaken.
                TakeOutcome::CapacityWait => {
                    let source_death_pending = self
                        .runtime
                        .lock()
                        .await
                        .has_pending_source_creature_deaths();
                    if source_death_pending {
                        use super::source_death::{KillDrainError, KillOutcome};
                        match Box::pin(self.drive_head_source_death_durable()).await {
                            Ok(KillOutcome::Worked) => continue,
                            Err(KillDrainError::Busy(busy)) => {
                                return Err(busy);
                            }
                            Err(error) => error.report(),
                            Ok(KillOutcome::Idle) => {}
                        }
                        return Ok(self.kill_reward_deferred(
                            "source_callback_unacknowledged",
                            Some(core_head.0),
                        ));
                    }
                    return Ok(self.kill_reward_deferred("capacity_wait", Some(core_head.0)));
                }
                TakeOutcome::Taken(taken) => taken,
            };
            let Some(entry) = taken.entry() else {
                return Ok(self.kill_reward_deferred("missing_taken_entry", Some(core_head.0)));
            };
            if !self
                .settle_quest_encounter_death(entry.target, &entry.creature, entry.facts.corpse)
                .await
            {
                taken.requeue();
                return Ok(self.kill_reward_deferred("quest_encounter_death", Some(core_head.0)));
            }
            let report = DurableKillSettle {
                admission: self,
                fence,
                event_rates: taken.event_rates,
                initial_loot_mints: taken.loot_mints,
            }
            .settle(entry, taken.inflight_before())
            .await;
            let report = match report {
                Ok(report) => report,
                Err(error) => {
                    taken.requeue();
                    if let Some(busy) = error.holder_busy() {
                        return Err(busy);
                    }
                    super::report_checkout_failure(&error);
                    return Ok(self.kill_reward_deferred("settlement_retry", Some(core_head.0)));
                }
            };
            if report.no_progression
                && let Some(creature) = taken.mark_no_progression_logged()
            {
                refuse("no_progression_binding", &creature);
            }
            let _attack = self.states.attack.lock().await;
            match report.verdict {
                SettleVerdict::Final => taken.finish(),
                SettleVerdict::Retry => {
                    taken.requeue();
                    return Ok(self.kill_reward_deferred("settlement_retry", Some(core_head.0)));
                }
            }
        }
        if self.states.attack.lock().await.kills().has_pending() {
            Ok(self.kill_reward_deferred("drain_limit", None))
        } else {
            Ok(DrainOutcome::Drained)
        }
    }

    pub(super) async fn reconcile_boss_achievement_queue(&self) -> DrainOutcome {
        self.monsters().reconcile_boss_achievement_queue().await
    }

    pub(super) async fn reconcile_boss_achievement_queue_typed(
        &self,
    ) -> Result<DrainOutcome, crate::durability::HolderBusy> {
        self.monsters()
            .reconcile_boss_achievement_queue_typed()
            .await
    }

    pub(super) async fn drain_released_boss_clocks(&self) {
        self.monsters().drain_released_boss_clocks().await;
    }

    async fn settle_boss_clock_without_rewards(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> bool {
        self.monsters()
            .settle_boss_clock_without_rewards(permit, entry)
            .await
    }

    pub(super) async fn seal_kill_rewards(&self, session: GameSessionId) -> KillRelease {
        self.monsters().seal_kill_rewards(session).await
    }
    pub(super) async fn settle_kill_release(&self, mark: Option<KillReleaseMark>, end: ReleaseEnd) {
        self.monsters().settle_kill_release(mark, end).await;
    }
    pub(super) async fn reconcile_kill_release(
        &self,
        mark: Option<KillReleaseMark>,
        end: ReleaseEnd,
    ) {
        self.monsters().reconcile_kill_release(mark, end).await;
    }
    pub(super) async fn release_orphaned_kills(&self, session: GameSessionId) {
        self.monsters().release_orphaned_kills(session).await;
    }
    pub(super) async fn forget_kill_release(&self, mark: Option<KillReleaseMark>) {
        self.monsters().forget_kill_release(mark).await;
    }
}

/// Copied Soul War onDeath settles XP before the ordinary drain can take the
/// death. Run the same victory/chest prerequisites first, including the exact
/// late-death classification; the XP transaction keeps its victory gate.
pub(super) async fn prepare_source_boss_victory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
) -> Result<bool, DurabilityError> {
    admission.settle_activity_boss_defeat(entry).await?;
    admission.prepare_boss_rewards(entry).await
}

struct DurableKillSettle<'s, 'a, 'f, 'g> {
    initial_loot_mints: usize,
    event_rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
    admission: &'s ComposedFreshAdmission<'a, 'f, 'g>,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
}

impl KillSettle for DurableKillSettle<'_, '_, '_, '_> {
    async fn settle(
        &self,
        entry: &PendingKillSettlement,
        inflight_before: usize,
    ) -> Result<SettleReport, DurabilityError> {
        if entry.soulpit_experience.is_some() {
            return self.settle_soulpit(entry).await;
        }
        if let Some(grant) = &entry.death_outfit_grant
            && grant
                .commit(
                    self.admission.root,
                    self.admission.character,
                    self.admission.holder,
                )
                .await
                .is_err()
        {
            return Ok(SettleReport {
                verdict: SettleVerdict::Retry,
                no_progression: false,
            });
        }
        let achievement = entry.boss_achievements.as_deref();
        if achievement.is_some() {
            // A reward writer can leave work even if its caller loses the commit reply.
            self.admission
                .states
                .boss_achievement_reconciled
                .store(false, std::sync::atomic::Ordering::Release);
        }
        let report = if let Some(report) = achievement.and_then(|a| a.settled_rewards.get()) {
            *report
        } else {
            super::hive_shared_kills::settle(self.admission, entry, self.fence)
                .await
                .map_err(progression_failure)?;
            super::grizzly_kills::settle(
                self.admission,
                entry,
                Box::pin(self.settle_durably(entry, inflight_before)),
            )
            .await?
        };
        // The separate idempotent grant may outlive this drain. It can only
        // start after the quest and applicable reward owners finish this death.
        if let Some(achievement) = achievement
            && achievement.settled_rewards.get().is_some()
        {
            self.admission
                .root
                .grant_boss_death_achievements(
                    self.admission.character,
                    self.admission.holder,
                    entry.facts.death,
                    achievement.work.clone(),
                )
                .await?;
        }
        self.admission
            .refresh_native_objective_recipients(entry)
            .await;
        // Hold the corpse pin through all kill descendants and any retained boss clock.
        if report.verdict == SettleVerdict::Final && entry.pending_boss_clock().is_none() {
            release_settled_corpse(
                &mut *self.admission.runtime.lock().await,
                entry,
                report.verdict,
            );
        }
        Ok(report)
    }
}

impl DurableKillSettle<'_, '_, '_, '_> {
    async fn settle_soulpit(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<SettleReport, DurabilityError> {
        let admission = self.admission;
        let permit = admission.spell_lane_permit().await?;
        let mut no_progression = false;
        let principal_gone = admission
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .proficiency_deaths
            .iter()
            .any(|death| death.occurrence == entry.facts.occurrence && death.reward_principal_gone);
        if !principal_gone
            && admission
                .progression_binding(entry.facts.principal.session)
                .is_some()
        {
            let mut entry = entry.clone();
            #[cfg(test)]
            if let Ok(barrier) = SOULPIT_ANIMUS_CHECKOUT.try_with(std::sync::Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            let masteries = admission
                .root
                .read_animus_masteries(admission.character, self.fence.character_id)
                .await
                .map_err(progression_failure)?;
            let base = entry
                .experience()
                .and_then(|xp| u64::try_from(xp.get()).ok())
                .unwrap_or(0);
            let mastered = masteries.iter().any(|key| key == &entry.creature);
            let amount = crate::combat::animus_mastery_experience(base, masteries.len(), mastered);
            let Ok(amount) = i64::try_from(amount) else {
                return Err(DurabilityError::InvalidConfiguration);
            };
            entry.soulpit_experience = Some(oteryn_simulation_determinism::ExactI64::new(amount));
            let party = admission
                .settle_party_experience(&permit, &entry)
                .await
                .map_err(progression_failure)?;
            match party.xp {
                Err(CombatDeathRewardXpError::Progression(error)) => {
                    return Err(progression_failure(error));
                }
                Ok(xp) => admission
                    .states
                    .soul_kills
                    .mark(super::soul_kill_live::soul_hook(&xp)),
                Err(_) => {}
            }
            admission
                .states
                .level_refresh
                .mark(party.leveled.iter().copied());
            admission.states.title_refresh.mark(party.leveled);
        } else if !principal_gone {
            no_progression = true;
        }
        drop(permit);
        admission
            .credit_weapon_proficiency_points(entry, Some(1500))
            .await;
        // Before the body may go: its receipts remember that the kill is counted.
        admission.count_settled_kill(entry, &[]).await;
        release_settled_corpse(
            &mut *admission.runtime.lock().await,
            entry,
            SettleVerdict::Final,
        );
        Ok(SettleReport {
            verdict: SettleVerdict::Final,
            no_progression,
        })
    }

    async fn modified_experience(
        &self,
        entry: &PendingKillSettlement,
        base: i64,
    ) -> Result<oteryn_simulation_determinism::ExactI64, DurabilityError> {
        let admission = self.admission;
        let masteries = admission
            .root
            .read_animus_masteries(admission.character, self.fence.character_id)
            .await
            .map_err(progression_failure)?;
        let mastered = masteries.iter().any(|key| key == &entry.creature);
        let base_xp = u64::try_from(base).unwrap_or(0);
        let animus_xp = animus_mastery_experience(base_xp, masteries.len(), mastered);
        Ok(oteryn_simulation_determinism::ExactI64::new(
            i64::try_from(animus_xp).unwrap_or(i64::MAX),
        ))
    }

    /// W22c: the corpse owner's live Wealth Duplex rolls the creature's base loot once more,
    /// without Gut (Crystal ff7ede59 `ondroploot_wealth_duplex.lua:61-63`, `gut = false`). The
    /// extra MINTs are reserved first; `false` waits for scope room. A roll that cannot fit even
    /// an idle scope is left out, so the kill still settles.
    async fn wealth_duplex(
        &self,
        entry: &PendingKillSettlement,
        row: &CreatureRewardRow,
        base: &CreatureRewardRow,
        loot_table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
        inflight_before: usize,
    ) -> bool {
        let entropy = u64::from_be_bytes(
            entry.facts.death.world_id().as_bytes()[8..]
                .try_into()
                .unwrap_or_default(),
        ) ^ entry.facts.death.actor_local_generation();
        let draw =
            u8::try_from(crate::domain::uniform_draw::uniform_draw(entropy, 0, 100)).unwrap_or(100);
        let rolls = oteryn_gameplay_items::loot_plan::wealth_duplex_extra_rolls(1, draw);
        let mut extended = loot_table.clone();
        for _ in 0..rolls {
            let mut extra: Vec<_> =
                orc_sam_backpack::ordinary_entries(&entry.creature, &base.loot_table.entries)
                    .filter(|loot| {
                        Some(loot.item.production_key.as_str()) != entry.world_loot_exclusion
                    })
                    .cloned()
                    .collect();
            apply_gut_to_loot(&mut extra, 0);
            extended.entries.extend(extra);
        }
        let seed = loot_plan_seed(entry.facts.death);
        let count = |table| {
            row.loot_table_ref
                .as_ref()
                .and_then(|reference| plan_creature_loot(seed, reference, table).ok())
                .map_or(0, |plan| plan.entries.len())
                + entry.callback_loot.len()
                + entry.corpse_bonus_mint_count()
        };
        let (before, after) = (count(loot_table), count(&extended));
        let extra = after.saturating_sub(before);
        if check_inflight_loot_mint_capacity(0, after).is_err() {
            return true;
        }
        if extra > 0
            && (check_inflight_loot_mint_capacity(inflight_before, after).is_err()
                || !self
                    .admission
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .reserve_extra_loot_mints(entry.facts.death, extra))
        {
            return false;
        }
        *loot_table = extended;
        true
    }
    /// The durable settle of one entry. Its future holds the principal's progression binding,
    /// whose policy carries the whole `CHARACTER_EXPERIENCE_TABLE_LEVELS` threshold table by
    /// value, across the reward writes, so [`KillSettle::settle`] keeps it on the heap: inline,
    /// it would grow every future that drains kills by several copies of that table.
    async fn settle_durably(
        &self,
        entry: &PendingKillSettlement,
        inflight_before: usize,
    ) -> Result<SettleReport, DurabilityError> {
        let admission = self.admission;
        if let Some(source) = entry.world_encounter
            && admission
                .root
                .credit_world_encounter_death(
                    admission.character,
                    admission.holder,
                    self.fence.item_fence(),
                    source,
                )
                .await
                .is_err()
        {
            return Ok(SettleReport {
                verdict: SettleVerdict::Retry,
                no_progression: false,
            });
        }
        if let Some(death) = &entry.seasonal_boss {
            let (scope, generation) = {
                let runtime = admission.runtime.lock().await;
                if runtime.owner_fence().is_err()
                    || runtime.binding().runtime_scope() != entry.facts.death.runtime_scope()
                    || runtime.binding().scope_generation()
                        != entry.facts.death.scope_ownership_generation()
                {
                    return Ok(SettleReport {
                        verdict: SettleVerdict::Retry,
                        no_progression: false,
                    });
                }
                (
                    runtime.binding().runtime_scope(),
                    runtime.binding().scope_generation(),
                )
            };
            if admission
                .root
                .credit_seasonal_boss(
                    admission.character,
                    admission.holder,
                    scope,
                    generation,
                    death.clone(),
                )
                .await
                .is_err()
            {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
        }
        if entry.spider_death.is_some()
            || entry.world_change.is_some()
            || entry.mummy_death.is_some()
        {
            let current = {
                let runtime = admission.runtime.lock().await;
                let digest = runtime.content_pin().server_artifact_digest();
                let revision = format!(
                    "sha256:{}",
                    digest
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
                (runtime.owner_fence().is_ok() && revision == entry.ground.content_revision).then(
                    || {
                        (
                            runtime.binding().runtime_scope(),
                            runtime.binding().scope_generation(),
                        )
                    },
                )
            };
            let Some((scope, generation)) = current else {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            };
            if let Some(death) = entry.mummy_death
                && admission
                    .root
                    .record_mummy_death(
                        admission.character,
                        admission.holder,
                        scope,
                        generation,
                        death,
                    )
                    .await
                    .is_err()
            {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
            if let Some(death) = entry.spider_death {
                admission
                    .root
                    .record_spider_nest_death(
                        admission.character,
                        admission.holder,
                        scope,
                        generation,
                        death,
                    )
                    .await?;
            }
            if let Some((epoch, event)) = &entry.world_change {
                match admission.root.credit_world_change_event(admission.character, admission.holder, scope, generation, *epoch, event.clone()).await {
                Ok(crate::durability::world_event::changes::counters::CreditOutcome::Applied { .. } |
                   crate::durability::world_event::changes::counters::CreditOutcome::AlreadyApplied) => {},
                Ok(crate::durability::world_event::changes::counters::CreditOutcome::Refused) => {
                    operator_event("world_change_credit_refused reason=stale_source_or_cycle");
                },
                Err(error) => return Err(error),
            }
            }
        }
        if entry.soulpit_experience.is_some() {
            return self.settle_soulpit(entry).await;
        }
        admission.credit_echo_warden_death(entry).await?;
        // W02 is a descendant of the committed native death independently of
        // personal rewards, ordinary corpse admission or the recipient's presence.
        self.admission.settle_activity_boss_defeat(entry).await?;
        if let Some(work) = &entry.death_outfit {
            let result = match admission
                .active_generation
                .and_then(|generation| generation.native_gameplay())
            {
                Some(native) => {
                    admission
                        .root
                        .grant_native_death_outfit(
                            admission.character,
                            admission.holder,
                            entry.facts.death,
                            work.outfit,
                            &work.recipients,
                            native,
                        )
                        .await
                }
                None => Err(crate::durability::DurabilityError::Unavailable),
            };
            if let Err(error) = result {
                operator_event(&format!("death_outfit_settle_deferred reason={error:?}"));
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
        }
        // Crystal grants BossStorage directly from the death's damage map. A missing
        // corpse reward row still has a canonical death and frozen quest recipients.
        if entry.row.is_none()
            && entry.encounter_experience.is_none()
            && (oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_some()
                || super::quest_kill_objectives::has_grave_boss_credit(entry))
        {
            let permit = admission.spell_lane_permit().await?;
            admission
                .settle_boss_without_experience(&permit, entry, true)
                .await
                .map_err(progression_failure)?;
        }
        let mut encounter_xp_settled = true;
        if let Some(experience) = entry.encounter_experience {
            let permit = admission.spell_lane_permit().await?;
            let mut captured = entry.clone();
            captured.encounter_experience =
                Some(self.modified_experience(entry, experience.get()).await?);
            match admission.settle_party_experience(&permit, &captured).await {
                Ok(party) => {
                    encounter_xp_settled = boss_xp_settled(&party.xp);
                    // Publish while the same Character revision slots and scope
                    // lane are held, so an activity handoff carries these marks.
                    admission
                        .states
                        .title_refresh
                        .mark(party.leveled.iter().copied());
                    admission.states.level_refresh.mark(party.leveled);
                    match party.xp {
                        Ok(xp) => admission
                            .states
                            .soul_kills
                            .mark(super::soul_kill_live::soul_hook(&xp)),
                        Err(CombatDeathRewardXpError::Progression(
                            CharacterProgressionError::Unavailable(error),
                        )) => return Err(error),
                        Err(_) => {}
                    }
                }
                Err(error) => {
                    operator_event(&format!("encounter_progression_deferred reason={error:?}"));
                    return Err(progression_failure(error));
                }
            }
        }
        // A real death may owe account awards even when no ordinary corpse
        // qualifies and the damage contributors have no payable experience.
        let awards_without_corpse = entry.row.is_none() && entry.has_boss_achievement_work();
        if awards_without_corpse {
            let permit = admission.spell_lane_permit().await?;
            admission
                .settle_boss_without_experience(&permit, entry, true)
                .await
                .map_err(progression_failure)?;
        }
        if let Some(boss) = &entry.bosstiary_only {
            let _permit = admission.spell_lane_permit().await?;
            let mut slot = admission
                .revision_sequencer
                .acquire(self.fence.character_id)
                .await;
            let session = DurabilitySession {
                root: admission.root,
                authority: admission.character,
                node: admission.holder,
            };
            let principal = RewardPrincipal {
                gameplay_fence: self.fence,
            };
            let result = crate::combat::settle_bosstiary(
                &session,
                &mut slot,
                &entry.facts,
                &principal,
                Some(boss),
            )
            .await;
            if let Err(CharacterProgressionError::Unavailable(error)) = result {
                return Err(error);
            }
            if matches!(result, Ok(true)) {
                admission.states.cyclopedia_tracker_refresh.mark(
                    self.fence.character_id,
                    TrackerKind::Bosstiary,
                    &boss.key,
                );
            }
            if let Err(ref error) = result {
                operator_event(&format!(
                    "kill_reward_bosstiary_failed creature={} reason={error:?}",
                    entry.creature
                ));
            }
            admission
                .credit_prey_kill(entry, None, &mut slot, self.fence)
                .await
                .map_err(progression_failure)?;
            admission.count_settled_kill(entry, &[]).await;
            let report = SettleReport {
                verdict: SettleVerdict::Final,
                no_progression: false,
            };
            return Ok(
                if awards_without_corpse || (result.is_ok() && encounter_xp_settled) {
                    record_settled_boss_rewards(entry, report)
                } else {
                    report
                },
            );
        }
        // Explicit native encounter XP and the Grizzly wrapper have settled.
        // A missing reward row admits no additional progression, Task Board,
        // equipment, proficiency or loot descendant.
        if entry.row.is_none() {
            if entry.prey_checkpoint.is_some() {
                let _permit = admission.spell_lane_permit().await?;
                let mut slot = admission
                    .revision_sequencer
                    .acquire(self.fence.character_id)
                    .await;
                admission
                    .credit_prey_kill(entry, None, &mut slot, self.fence)
                    .await
                    .map_err(progression_failure)?;
            }
            admission.count_settled_kill(entry, &[]).await;
            let report = SettleReport {
                verdict: SettleVerdict::Final,
                no_progression: false,
            };
            return Ok(if awards_without_corpse || encounter_xp_settled {
                record_settled_boss_rewards(entry, report)
            } else {
                report
            });
        }
        // SPELL-LOCK-2: qualify the party roster and equipment under the existing
        // lane before acquiring any Character revision slot.
        #[cfg(test)]
        if let Ok(barrier) = BEFORE_ORDINARY_KILL_LANE.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let from_memory = match self.experience_from_memory(entry).await? {
            FromMemory::No => None,
            FromMemory::Listed(party) => Some(party),
            FromMemory::Wait => {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
        };
        let permit = admission.spell_lane_permit().await?;
        if entry.row.as_ref().is_some_and(|row| row.race.is_some()) {
            admission
                .freeze_task_board_recipients(&permit, entry)
                .await
                .map_err(progression_failure)?;
        }
        if !admission.prepare_boss_rewards(entry).await? {
            admission
                .states
                .attack
                .lock()
                .await
                .kills()
                .state()
                .refuse_source_drop(entry, SourceDropRefusalReason::InvalidBossRewardPlan);
            return Ok(SettleReport {
                verdict: SettleVerdict::Final,
                no_progression: false,
            });
        }
        let proficiency_only = admission
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .proficiency_deaths
            .iter()
            .any(|death| death.occurrence == entry.facts.occurrence && death.reward_principal_gone);
        if proficiency_only {
            admission
                .settle_boss_without_experience(&permit, entry, true)
                .await
                .map_err(progression_failure)?;
            drop(permit);
            if let Some(race) = entry.row.as_ref().and_then(|row| row.race.as_ref()) {
                admission
                    .credit_frozen_task_board_recipients(entry, race.key())
                    .await?;
            }
            admission.credit_weapon_proficiency_kill(entry).await;
            admission.count_settled_kill(entry, &[]).await;
            return Ok(record_settled_boss_rewards(
                entry,
                SettleReport {
                    verdict: SettleVerdict::Final,
                    no_progression: false,
                },
            ));
        }
        // A session without an XP binding keeps its existing no-write XP refusal.
        // Its admitted private rewards still use the same canonical death owner.
        if admission
            .progression_binding(self.fence.game_session_id)
            .is_none()
            && (entry.boss_reward_plan.get().is_some()
                || (entry.has_boss_achievement_work() && !entry.has_corpse()))
        {
            admission
                .settle_boss_without_experience(&permit, entry, false)
                .await
                .map_err(progression_failure)?;
        }
        if entry.talisman.get().is_none()
            && let Some(race) = entry.row.as_ref().and_then(|row| row.race.as_ref())
        {
            let Ok(occurrence) =
                crate::durability::bestiary_progress::BestiaryKillOccurrence::from_bytes(
                    entry.facts.occurrence,
                )
            else {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            };
            // One drain reuses its admitted identity for several queued deaths. Earlier
            // descendants can advance the revision, so capture at the sequencer's current
            // cursor. Release this slot before acquiring the sorted party XP slots below.
            let mut slot = admission
                .revision_sequencer
                .acquire(self.fence.character_id)
                .await;
            let expected_character_revision = slot
                .cursor(admission.root, admission.character)
                .await
                .map_err(|error| match error {
                    CharacterAuthorityError::Unavailable(error) => error,
                    _ => DurabilityError::CommitRejected,
                })?;
            let fence = crate::durability::character_progression::CurrentCharacterGameplayFence {
                expected_character_revision,
                ..self.fence
            };
            let snapshot = admission
                .root
                .capture_bestiary_talisman(
                    admission.character,
                    admission.holder,
                    fence,
                    occurrence,
                    race,
                )
                .await
                .map_err(|error| match error {
                    BestiaryProgressError::Unavailable(error) => error,
                    _ => DurabilityError::CommitRejected,
                })?;
            let _ = entry.talisman.set(snapshot);
        }
        let mut entry = entry.clone();
        let event_rates = self.event_rates;
        let row = prepare_experience(admission, &mut entry, event_rates)
            .await
            .map_err(progression_failure)?;
        let party = if from_memory.is_some() {
            from_memory
        } else if admission
            .progression_binding(self.fence.game_session_id)
            .is_some()
        {
            match admission.settle_party_experience(&permit, &entry).await {
                Ok(party) => Some(party),
                Err(error) => {
                    operator_event(&format!("party_xp_settle_deferred reason={error:?}"));
                    // The corpse is the last writer for a boss achievement roster.
                    // A retryable XP failure must leave that writer uncommitted.
                    if matches!(
                        &error,
                        CharacterProgressionError::Unavailable(error)
                            if error.is_holder_unavailable() || entry.has_boss_achievement_work()
                    ) || entry.pending_boss_clock().is_some()
                        || super::quest_kill_objectives::has_grave_boss_credit(&entry)
                    {
                        return Err(progression_failure(error));
                    }
                    Some(super::party_kill_settlement::SettledPartyXp {
                        xp: Err(CombatDeathRewardXpError::Progression(error)),
                        slots: Vec::new(),
                        leveled: Vec::new(),
                        shared_loot: None,
                    })
                }
            }
        } else {
            None
        };
        let party_was_settled = party.is_some();
        let (party_xp, mut other_slots, mut leveled, shared_loot) = party
            .map_or((None, Vec::new(), Vec::new(), None), |p| {
                (Some(p.xp), p.slots, p.leveled, p.shared_loot)
            });
        let mut slot = if let Some(index) = other_slots
            .iter()
            .position(|s| s.character_id() == self.fence.character_id)
        {
            other_slots.remove(index)
        } else {
            admission
                .revision_sequencer
                .acquire(self.fence.character_id)
                .await
        };
        let expected_character_revision = slot
            .cursor(admission.root, admission.character)
            .await
            .map_err(|error| match error {
                CharacterAuthorityError::Unavailable(error) => error,
                _ => DurabilityError::CommitRejected,
            })?;
        let fence = crate::durability::character_progression::CurrentCharacterGameplayFence {
            expected_character_revision,
            ..self.fence
        };
        let bestiary = CreatureDeathBestiaryInput {
            race: row.race.clone(),
            corpse_source: if REWARDS.quest_remains.contains(&entry.creature)
                || matches!(
                    entry.creature.as_str(),
                    oteryn_gameplay_quests::quest::make_believe::CULT_INITIATE
                        | oteryn_gameplay_quests::quest::make_believe::MOONSILVER_CUSTODIAN
                )
                || (row.race.is_none()
                    && oteryn_gameplay_quests::quest::reward_callbacks::reads_corpse_of(
                        &entry.creature,
                    )) {
                // Quest USE qualifies these remains through their original Creature identity.
                admission.active_generation.and_then(|generation| {
                    generation
                        .native_gameplay()?
                        .creature_profiles()
                        .records
                        .iter()
                        .map(|record| &record.profile.target)
                        .find(|target| target.key == entry.creature)
                        .map(|target| crate::durability::item_mint::TypedDefinitionRef {
                            family: "Creature".into(),
                            production_key: target.key.clone(),
                            revision_ref: target.revision.clone(),
                        })
                })
            } else {
                None
            },
            boss: row.boss.clone(),
            talisman: entry.talisman.get().cloned(),
            listed: entry.lists_bestiary(),
        };
        let listed_corpse = self.listed_corpse(&entry, &row, &bestiary);
        let corpse_facts = if entry.prepared_loot.get().is_some() {
            None
        } else {
            match self.corpse_route(&entry, listed_corpse).await? {
                CorpseRoute::Commit => None,
                CorpseRoute::List(facts) => Some(facts),
                CorpseRoute::Wait => {
                    return Ok(SettleReport {
                        verdict: SettleVerdict::Retry,
                        no_progression: false,
                    });
                }
            }
        };
        let (loot_table, tutorial_corruptor) = if let Some(saved) = entry.prepared_loot.get() {
            let tutorial = match saved.tutorial.clone() {
                Some(claim) => Some(
                    claim
                        .with_current_fence(fence)
                        .ok_or(DurabilityError::CommitRejected)?,
                ),
                None => None,
            };
            (saved.table.clone(), tutorial)
        } else {
            let retained_corpse_bonus = entry
                .corpse_bonus_loot
                .as_ref()
                .and_then(|bonus| bonus.prepared.get());
            let loot_table = if let Some(retained) = retained_corpse_bonus {
                retained.clone()
            } else {
                let mut loot_table = row.loot_table.clone();
                if let Some(race) = &row.race {
                    let bonus = entry
                        .talisman
                        .get()
                        .map_or(0, |snapshot| snapshot.bonuses(race.key())[2]);
                    apply_talisman_loot_bonus(&mut loot_table, bonus);
                }
                if entry.boss_reward.is_none() {
                    let bonus = entry
                        .boss_slot_bonuses
                        .get()
                        .and_then(|v| {
                            v.iter()
                                .find(|(c, _)| c == entry.facts.principal.character.as_bytes())
                        })
                        .map_or(0, |(_, b)| *b);
                    super::boss_encounter::apply_slot_loot_bonus(
                        &mut loot_table,
                        bonus,
                        entry.facts.occurrence,
                        |key| admission.reward_table().is_daily_boss_equipment(key),
                    );
                }
                // The captured reward principal is Global's highest-damage loot owner. Read its live
                // session value only after the current fence has been requalified; party members' stamina
                // affects their XP, not ownership of this corpse's loot.
                let live_stamina = admission
                    .states
                    .spell_states
                    .lock()
                    .await
                    .live_stamina(entry.facts.principal.actor, entry.facts.principal.session);
                let robbery_bag = entry.facts.bank_robbery.and_then(|_| {
                    loot_table
                        .entries
                        .iter()
                        .find(|loot| {
                            loot.item.production_key
                                == crate::durability::world_event::bank_robbery::BAG
                        })
                        .cloned()
                });
                use crate::durability::world_event::vintage;
                if row.corpse_item.is_some()
                    && vintage::berry_drop_creature(&entry.creature)
                    && admission
                        .root
                        .vintage_berry_season(admission.world_id, admission.reset_epoch)
                        .await
                        .unwrap_or(false)
                    && let Some(item) = admission
                        .reward_table()
                        .admitted_source_item(REWARDS.berry_item)
                {
                    loot_table.entries.push(crate::combat::LootTableEntry {
                        item: item.clone(),
                        min_count: REWARDS.berry_count,
                        max_count: REWARDS.berry_count,
                        probability_ppm: Some(vintage::BERRY_DROP_PPM),
                        details: Default::default(),
                    });
                }
                apply_hunting_stamina_to_loot(&mut loot_table, live_stamina);
                let receives_loot = live_stamina
                    .is_none_or(oteryn_gameplay_characters::stamina::hunting_loot_allowed);
                let mut duplex = false;
                if loot_table.entries.is_empty()
                    && let Some(bag) = &robbery_bag
                {
                    loot_table.entries.push(bag.clone());
                }
                // SV09: two full rolls for Double Loot; Reward System loot is excluded.
                if entry.boss_reward.is_none() {
                    apply_scheduled_loot_rate(
                        &mut loot_table,
                        self.event_rates.loot,
                        &entry.creature,
                    );
                }
                if !loot_table.entries.is_empty() {
                    #[cfg(test)]
                    if let Ok(barrier) = FORGE_LOOT_CHECKOUT.try_with(Arc::clone) {
                        barrier.0.notify_one();
                        barrier.1.notified().await;
                    }
                    // A busy holder fails fast here: this settle holds the Channel
                    // spell lane, so the kill is requeued and retried by the next drain.
                    let active = match &corpse_facts {
                        Some(facts) => facts.wealth_duplex,
                        None => admission
                            .root
                            .wealth_duplex_active(admission.character, self.fence.character_id)
                            .await
                            .map_err(|error| match error {
                                ItemUseError::Unavailable(error) => error,
                                _ => DurabilityError::CommitRejected,
                            })?,
                    };
                    let single = loot_table.entries.len();
                    if active
                        && let Ok(base) = admission.reward_table().row(&entry.creature)
                        && !self
                            .wealth_duplex(&entry, &row, &base, &mut loot_table, inflight_before)
                            .await
                    {
                        return Ok(SettleReport {
                            verdict: SettleVerdict::Retry,
                            no_progression: false,
                        });
                    }
                    duplex = loot_table.entries.len() > single;
                }
                entry.loot_words.settle(receives_loot, duplex);
                if let Some(bag) = robbery_bag {
                    // The recovery item remains guaranteed under ordinary loot-rate
                    // modifiers. Full additional rolls retain their distinct causes.
                    let bag_key = &bag.item.production_key;
                    for loot in loot_table
                        .entries
                        .iter_mut()
                        .filter(|loot| &loot.item.production_key == bag_key)
                    {
                        loot.probability_ppm = bag.probability_ppm;
                        loot.details.rated_probability_ppm = None;
                    }
                }
                if row.corpse_item.is_some() {
                    super::quest_death_loot::append(&mut loot_table, &entry);
                }
                if row.corpse_item.is_some()
                    && let Some(bonus) = &entry.corpse_bonus_loot
                {
                    loot_table.entries.extend(bonus.sliver.iter().cloned());
                    if let Some(reference) = row.loot_table_ref.as_ref() {
                        super::gem_atelier_drops::append_corpse_gems(
                            &mut loot_table,
                            loot_plan_seed(entry.facts.death),
                            reference,
                            &bonus.gems,
                        );
                    }
                    let _ = bonus.prepared.set(loot_table.clone());
                }
                loot_table
            };
            // Ordinary stamina/event/duplex transforms must never remove or multiply
            // the one-shot tutorial reward. Its arm is consumed by the atomic MINT.
            let (loot_table, tutorial_corruptor) = admission
                .tutorial_corruptor_table(fence, &entry, loot_table)
                .await?;

            let _ = entry.prepared_loot.set(PreparedKillLoot {
                table: loot_table.clone(),
                tutorial: tutorial_corruptor.clone(),
            });
            (loot_table, tutorial_corruptor)
        };
        // The cached first table can contain more ordinary rolls than this
        // retry's live modifiers reserved. Charge only its positive shortfall;
        // the existing take and extras are both released on every requeue/end.
        if let Some(reference) = row.loot_table_ref.as_ref()
            && let Ok(plan) =
                plan_creature_loot(loot_plan_seed(entry.facts.death), reference, &loot_table)
            && !admission
                .states
                .attack
                .lock()
                .await
                .kills()
                .ensure_loot_mint_reservation(
                    entry.facts.death,
                    self.initial_loot_mints,
                    plan.entries.len(),
                )
        {
            return Ok(SettleReport {
                verdict: SettleVerdict::Retry,
                no_progression: false,
            });
        }
        let recorded = self
            .record_corpse(
                &entry,
                corpse_facts.and_then(|facts| facts.room),
                listed_corpse.filter(|_| party_was_settled && tutorial_corruptor.is_none()),
                row.loot_table_ref
                    .as_ref()
                    .map(|reference| (reference, &loot_table)),
                inflight_before,
            )
            .await;
        let was_recorded = recorded.is_some();
        if was_recorded
            && !leveled.is_empty()
            && let Some(journal) = admission.states.journal.get()
        {
            journal.save_early();
        }
        let input = CreatureDeathRewardInput::<CHARACTER_EXPERIENCE_TABLE_LEVELS> {
            recorded,
            tutorial_corruptor,
            atomic_source_loot: entry
                .source_callback_loot
                .as_ref()
                .is_some_and(|source| source.selected_item().is_some()),
            boss_achievement: entry
                .boss_achievements
                .as_ref()
                .filter(|_| party_xp.as_ref().is_none_or(boss_xp_settled))
                .map(|achievement| achievement.work.clone()),
            corpse_item: row.corpse_item.clone(),
            loot_table_ref: row.loot_table_ref.clone(),
            loot_table,
            ground: entry.ground.clone(),
            inflight_loot_mints_before_this_death: inflight_before,
            reward_principals: vec![RewardPrincipal {
                gameplay_fence: fence,
            }],
            xp_amount: row.xp_amount,
            // ARCH-PROGRESSION-SOURCE-0 §1.4: the principal's own session binding; an unbound
            // session settles corpse and loot only (`no_progression_binding`).
            progression: admission
                .progression_binding(self.fence.game_session_id)
                .map(|binding| (*binding).clone()),
        };
        let session = DurabilitySession {
            root: admission.root,
            authority: admission.character,
            node: admission.holder,
        };
        let mut outcome = if let Some(xp) = party_xp {
            settle_creature_death_rewards_with_party_experience(
                &permit,
                entry.facts,
                &session,
                &mut slot,
                input,
                bestiary,
                xp,
            )
            .await
        } else {
            settle_creature_death_rewards_with_bestiary(
                &permit,
                entry.facts,
                &session,
                &mut slot,
                input,
                bestiary,
            )
            .await
        };
        let loot_source_generation = admission
            .states
            .server_messages
            .loot_generation(entry.facts.principal.session);
        let mut party_loot = Vec::new();
        if let Ok(outcome) = &outcome {
            if entry.ground.boss_spawn.is_some() && matches!(outcome.rewards.loot, Ok(Some(_))) {
                let _ = entry.boss_clock_settled.set(());
            }
            party_loot = admission
                .analyser_loot(
                    &entry,
                    party_was_settled && xp_retryable(&outcome.rewards.xp),
                    matches!(outcome.rewards.loot, Ok(Some(_))),
                    &outcome.rewards.committed_loot,
                )
                .await;
            admission
                .count_settled_kill(&entry, &outcome.rewards.committed_loot)
                .await;
            if !party_was_settled && let Ok(xp) = &outcome.rewards.xp {
                let award = match xp {
                    crate::durability::character_progression::ExperienceCommitOutcome::Committed(award)
                    | crate::durability::character_progression::ExperienceCommitOutcome::AlreadyCommitted(award) => award,
                };
                let receipts = admission.analyser_receipts(entry.target).await;
                if let Ok(mut receipts) = receipts.lock()
                    && receipts.xp.insert(award.character_id)
                {
                    admission.states.analyser.push(
                        entry.facts.principal.actor,
                        entry.facts.principal.session,
                        oteryn_protocol_oteryn::analyser::AnalyserFact::Experience {
                            raw: u64::try_from(row.xp_amount.get()).unwrap_or(0),
                            gained: u64::try_from(award.experience_awarded.get()).unwrap_or(0),
                        },
                    );
                }
            }
        }
        // Publish every committed recipient effect while its revision slots
        // and the source lane are still held. An activity handoff takes these
        // same guards, so it cannot move the Character between award and mark.
        if let Ok(outcome) = &outcome
            && let Ok(xp) = &outcome.rewards.xp
        {
            leveled.extend(super::level_up_live::leveled_character(xp));
        }
        // P12a: completed Bestiary entries can unlock Beastly or a class title even when
        // the race has no individual kill-count title (PR #2782 Q2).
        // A kill in the list marks them after its save (`list_saver.rs`).
        let titled = row.race.as_ref().is_some_and(|race| {
            !entry.lists_bestiary()
                && oteryn_protocol_oteryn::character_info::TRACKED_CREATURES.contains(&race.key())
        }) || row.boss.is_some()
            || outcome.as_ref().is_ok_and(|settled| {
                matches!(&settled.bestiary, Ok(CombatBestiaryOutcome::Recorded(kill))
                    if bestiary_completion_affects_titles(kill))
            });
        admission.states.title_refresh.mark(
            leveled
                .iter()
                .copied()
                .chain(titled.then_some(fence.character_id)),
        );
        admission.states.level_refresh.mark(leveled);
        if let Ok(outcome) = &outcome
            && let Ok(xp) = &outcome.rewards.xp
        {
            admission
                .states
                .soul_kills
                .mark(super::soul_kill_live::soul_hook(xp));
        }
        // P22d: a committed Bestiary or Bosstiary kill refreshes the tracker it is on.
        if let Ok(outcome) = &outcome {
            let marks = &admission.states.cyclopedia_tracker_refresh;
            if let Ok(CombatBestiaryOutcome::Recorded(BestiaryKillOutcome::Committed(kill))) =
                &outcome.bestiary
            {
                marks.mark(kill.character_id, TrackerKind::Bestiary, &kill.race_key);
            }
            if matches!(outcome.bosstiary, Ok(true))
                && let Some(boss) = &row.boss
            {
                marks.mark(self.fence.character_id, TrackerKind::Bosstiary, &boss.key);
            }
        }
        let mut report = classify(&entry.creature, &mut outcome);
        // PREY-DIFF (2026-11-01): keep the kill queued until its idempotent
        // measurement is committed against this exact live selection.
        if report
            .as_ref()
            .is_ok_and(|settled| settled.verdict == SettleVerdict::Final)
            && let Ok(committed) = &outcome
            && let Err(error) = admission
                .credit_prey_kill(&entry, Some(&committed.rewards.loot), &mut slot, fence)
                .await
        {
            report = Err(progression_failure(error));
        }
        // No leaf notification lock survives this point. Release revisions and
        // lane before descendants that take the native runtime or reenter a lane.
        drop(slot);
        drop(other_slots);
        drop(permit);
        admission
            .party_loot_notice(
                &entry,
                &party_loot,
                loot_source_generation,
                shared_loot.as_ref(),
            )
            .await;
        // Never complete the bounty while this death's Bestiary/loot receipt is unresolved.
        // Crystal creature.cpp:536-590 credits every contributor and enabled shared-XP party.
        if report
            .as_ref()
            .is_ok_and(|settled| settled.verdict == SettleVerdict::Final)
            && outcome.is_ok()
            && let Some(race) = &row.race
            && let Err(error) = admission
                .credit_frozen_task_board_recipients(&entry, race.key())
                .await
        {
            report = Err(error);
        }
        if outcome.is_ok() {
            admission.credit_weapon_proficiency_kill(&entry).await;
        }
        // Crystal boss_lever_death.lua:21-32 keeps the physical corpse in the room.
        // Refresh ordinary Ground views for both first commits and retained/replayed
        // corpse receipts, including a resumed settle after commit cancellation. A corpse in the
        // list changes no stored row yet, and its save asks for the refresh.
        if !was_recorded
            && let Ok(outcome) = &outcome
            && matches!(
                outcome.rewards.loot,
                Ok(_) | Err(CombatDeathRewardLootError::Mint(_, _))
            )
        {
            admission.states.loop_ground.invalidate();
        }
        let source_plain_body = self.is_plain_body(entry.row.as_deref());
        let mut runtime = admission.runtime.lock().await;
        if !source_plain_body
            && let Ok(outcome) = &outcome
            && let CorpseBind::Refused(error) =
                bind_settled_corpse(&mut runtime, &entry, &outcome.rewards.loot)
        {
            operator_event(&format!(
                "kill_reward_corpse_unbound creature={} reason={error:?}",
                entry.creature
            ));
            // The committed MINT is replayable after transient projection allocation failure.
            if matches!(error, CarrierError::AllocationFailed) {
                return report.map(|mut report| {
                    report.verdict = SettleVerdict::Retry;
                    report
                });
            }
        }
        if source_plain_body && outcome.is_ok() {
            admission.states.loop_ground.invalidate();
        }
        if outcome.as_ref().is_ok_and(|outcome| {
            outcome.rewards.loot.is_ok() && boss_xp_settled(&outcome.rewards.xp)
        }) {
            report.map(|report| record_settled_boss_rewards(&entry, report))
        } else {
            report
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn credit_frozen_task_board_recipients(
        &self,
        entry: &PendingKillSettlement,
        race: &str,
    ) -> Result<(), DurabilityError> {
        let Some(recipients) = entry.task_board_recipients.get() else {
            return Err(DurabilityError::CommitRejected);
        };
        for recipient in recipients {
            if recipient.unwanted {
                self.restore_quest_copy(recipient.fence.game_session_id)
                    .await;
                continue;
            }
            let Some(current) = self
                .current_quest_fence_durable(recipient.fence.game_session_id)
                .await?
            else {
                // D52: never move an original grant to a replacement physical session.
                continue;
            };
            if current.character_id != recipient.fence.character_id
                || current.character_lease_generation != recipient.fence.character_lease_generation
                || current.runtime_scope != recipient.fence.runtime_scope
                || current.scope_ownership_generation != recipient.fence.scope_ownership_generation
            {
                continue;
            }
            self.credit_task_board_kill_durable(current, race, recipient.occurrence)
                .await
                .map_err(progression_failure)?;
        }
        Ok(())
    }

    async fn credit_weapon_proficiency_kill(&self, entry: &PendingKillSettlement) {
        self.monsters().credit_weapon_proficiency_kill(entry).await;
    }

    async fn credit_weapon_proficiency_points(
        &self,
        entry: &PendingKillSettlement,
        points: Option<u32>,
    ) {
        self.monsters()
            .credit_weapon_proficiency_points(entry, points)
            .await;
    }
}

/// Crystal player.cpp:6584-6607,12932-12936: only the non-summon stack-40 kill
/// awards 1500 weapon points. It uses this existing proficiency owner and its normal
/// contributor window, current equipment, daily bonus, duplicate and checkpoint rules.
pub(super) fn credit_soulpit_weapon_proficiency(
    owner: &mut super::weapon_proficiency::WeaponProficiencyDispatch,
    reward: &super::soulpit::runtime::SoulpitBossReward,
    session: GameSessionId,
    contributor: crate::domain::weapon_proficiency::ProficiencyKillContributor<'_>,
    daily_streak: u32,
) -> Option<u32> {
    if reward.death.tag.stack != crate::domain::soulpit::SoulpitStack::Boss
        || reward.death.tag.is_summon
        || !reward.death.damage_shares.iter().any(|share| {
            share.session == Some(session)
                && share.total > 0
                && share.last_damage_at_ms == Some(contributor.last_damage_at_ms)
        })
    {
        return None;
    }
    use sha2::{Digest, Sha256};
    let roll = Sha256::new()
        .chain_update(b"oteryn:daily-proficiency:v2\0")
        .chain_update(reward.occurrence)
        .chain_update(session.as_bytes())
        .finalize();
    let roll = (u16::from_be_bytes([roll[0], roll[1]]) % 100) as u8;
    owner.dispatch_kill(super::weapon_proficiency::KillDispatch {
        death_occurrence: reward.occurrence,
        death_at_ms: reward.death_at_ms,
        creature_is_summon: false,
        points: daily_proficiency_points(Some(1500), daily_streak, roll),
        contributor,
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "kill_reward/soulpit_tests.rs"]
mod soulpit_proficiency_tests;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn record_creature_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        sink: KillSink<'_>,
        target: ExactActorRef,
        lethal: CapturedRewardPrincipal,
        now_ms: u64,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    ) {
        self.monsters()
            .record_creature_kill(runtime, sink, target, lethal, now_ms, observed_at);
    }
}

#[cfg(test)]
#[path = "kill_reward_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod party_loot_tests {
    use super::*;
    use crate::combat::LootDefinitionRef;
    use crate::content::item_ref::ItemDefinitionIndex;
    use crate::domain::currency::Coin;
    use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
    use crate::gameplay_transport::{
        actor_spell::tests::runtime_with_capacity,
        analyser::{AnalyserStreams, DeathReceipts, race},
    };
    use oteryn_gameplay_entities::{PartyMemberSnapshot, PartyPresence, PartySnapshot};
    use oteryn_protocol_oteryn::analyser::{
        AnalyserFact, AnalyserItemCount, decode_analyser_facts,
    };
    use std::num::NonZeroU16;

    #[test]
    fn party_kill_loot_notice_reaches_members() {
        check_party_kill_loot(false, true);
    }

    #[test]
    fn party_kill_loot_does_not_change_a_peers_personal_totals() {
        check_party_kill_loot(true, true);
    }

    #[test]
    fn solo_kill_loot_notice_reaches_only_the_owner() {
        check_party_kill_loot(false, false);
    }

    #[allow(
        clippy::expect_used,
        reason = "fixture and wire assertions name the failed step"
    )]
    fn check_party_kill_loot(accounting: bool, in_party: bool) {
        use crate::gameplay_transport::raid_notices::ServerMessageHub;
        use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
        let messages = ServerMessageHub::default();
        let tags = [31, 32, 33, 34];
        let (mut runtime, principal_actor, principal_session) =
            runtime_with_capacity(tags[0], tags.len());
        let id = |tag| [0, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let streams = AnalyserStreams::default();
        let players = tags.map(|tag| {
            let (actor, session) = if tag == tags[0] {
                (principal_actor, principal_session)
            } else {
                let session = GameSessionId::decode(&id(tag)).expect("session");
                let reservation = runtime.reserve_fresh_session(session).expect("reserve");
                (
                    runtime.commit_fresh_session(reservation).expect("actor"),
                    session,
                )
            };
            let character = CharacterId::decode(&id(tag)).expect("character");
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(character, 1).expect("lease"),
                )
                .expect("bind");
            runtime
                .initialize_pinned_test_position(
                    actor,
                    MovementLocalPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    },
                )
                .expect("position");
            assert_eq!(streams.snapshot(actor, session, 1, None), Some(false));
            assert!(messages.join(session, 1));
            (actor, session, character)
        });
        let [(actor, session, character), member, other_member, outsider] = players;
        let party = PartySnapshot {
            world: *runtime.binding().world_id().as_bytes(),
            character: *character.as_bytes(),
            party_id: Some(id(35)),
            revision: Some(1),
            leader: Some(*character.as_bytes()),
            shared_xp_enabled: false,
            members: [character, member.2, other_member.2]
                .into_iter()
                .zip(1..)
                .map(|(character, invitation_order)| PartyMemberSnapshot {
                    character: *character.as_bytes(),
                    invitation_order,
                    presence_revision: 1,
                    presence: PartyPresence::Channel,
                    channel: runtime
                        .binding()
                        .channel_id()
                        .map(|channel| *channel.as_bytes()),
                })
                .collect(),
            observed_database_micros: 1,
        };
        assert!(party.is_well_formed());
        let index = ItemDefinitionIndex::decode(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/item-keys.json"
        ))
        .expect("item index");
        let coin = Coin::Gold;
        let key = coin.production_key();
        let revision = index.revision(key).expect("coin revision");
        let definition = LootDefinitionRef::new("Item", key, revision);
        let committed = [(
            crate::durability::item_mint::CommittedItemMint {
                transaction_id: id(36),
                event_id: id(37),
                item_instance_id: id(38),
                occurred_at_unix_ms: 1,
                envelope_sha256: [31; 32],
            },
            definition,
            1,
        )];
        let principal = CapturedRewardPrincipal {
            character,
            lease_generation: 1,
            session,
            actor,
        };
        let receipts = Mutex::new(DeathReceipts::default());
        let creature = "oteryn:creature.rat";
        let publish = || {
            streams.publish_kill_loot(
                &runtime,
                &receipts,
                &index,
                (&principal, creature),
                Some((
                    &messages,
                    in_party.then_some(&party),
                    None,
                    "active prey bonus",
                )),
                &committed,
            )
        };
        let expected = vec![AnalyserFact::KillLoot {
            race: race(creature),
            corpse_items: vec![AnalyserItemCount {
                item_type: index
                    .definition_ref("Item", key, revision)
                    .expect("coin type"),
                count: NonZeroU16::MIN,
            }],
            gold: coin.worth(),
        }];

        if accounting {
            // The peer has its own loot awaiting delivery when the party member kills.
            streams.push(member.0, member.1, expected[0].clone());
        }
        publish();
        let bytes = streams
            .next(actor, session, 1)
            .expect("owner's committed loot");
        assert_eq!(
            decode_analyser_facts(&bytes).expect("kill loot fact"),
            expected
        );
        if accounting {
            let bytes = streams
                .next(member.0, member.1, 1)
                .expect("peer's own loot");
            assert_eq!(
                decode_analyser_facts(&bytes).expect("peer's loot facts"),
                expected
            );
        }
        for (actor, session, _) in [member, other_member] {
            assert!(streams.next(actor, session, 1).is_none());
        }
        let notified = if in_party {
            vec![players[0], member, other_member]
        } else {
            vec![players[0]]
        };
        for (_, session, _) in [players[0], member, other_member] {
            let expected = notified.iter().any(|player| player.1 == session).then(|| {
                ServerMessage::StatusText(format!(
                    "Loot of {creature}: a gold coin (active prey bonus)."
                ))
            });
            assert_eq!(messages.take(session, 1), expected);
        }
        assert!(streams.next(outsider.0, outsider.1, 1).is_none());
        assert!(messages.take(outsider.1, 1).is_none());
        publish();
        for (actor, session, _) in players {
            assert!(streams.next(actor, session, 1).is_none(), "replayed mint");
            assert!(messages.take(session, 1).is_none(), "replayed loot notice");
        }
    }
}
