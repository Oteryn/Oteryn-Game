//! The native half of the shared activity handoff.
//!
//! Durable receipts decide whether identities changed. This owner freezes the
//! actual source actors, reserves actual destination slots, and retains both the
//! physical token and the moved live spell state while COMMIT is uncertain. No
//! runtime lock is held across SQL. Cancellation cannot drop an extracted player.

use super::ComposedFreshAdmission;
use super::activity_runtime::ScopeKey;
use super::connection::{AdmittedSession, ControllerBinding, FirstEntryOutcome};
use super::kill_reward::{DrainOutcome, ReleaseEnd};
use crate::durability::activity_handoff::{
    ActivityContentPin, ActivityEnterOutcome, ActivityEnterRequest, ActivityHandoffOwner,
    ActivityRefusal,
};
use crate::durability::character_last_position::LastVitals;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ActivityTransferMember, CharacterLease, GameSessionState, MovementLocalPosition,
    RuntimeScopeRefV1,
};
use std::sync::Arc;

use oteryn_gameplay_dispatch_activities::gameplay_transport::native_activity::receipt_matches;
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::native_activity::{
    NativeActivityError, activity_continuity, boss_room_native_ready, finish_activity_kills,
    refresh_activity_accounts, seal_activity_kills,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    ActivityAttemptKey, NativeActivityAttempt, NativeActivityCommit, NativeActivityOutcome,
};

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn prune_refused_activity_attempts(
        &self,
        policy: super::activity_runtime::ActivityRefusalPrune,
    ) -> Result<(), ()> {
        self.activities()
            .prune_refused_activity_attempts(policy)
            .await
    }

    pub(super) async fn prune_completed_activity_entries(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<(), ()> {
        self.activities()
            .prune_completed_activity_entries(scope, generation)
            .await
    }

    pub(super) async fn settle_native_activity_connection(
        &self,
        admitted: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        self.activities()
            .settle_native_activity_connection(admitted)
            .await
    }

    pub(super) async fn drain_native_activity_attempts(&self) -> Result<(), ()> {
        self.activities().drain_native_activity_attempts().await
    }
    pub(super) fn publish_activity_commit(&self, commit: &NativeActivityCommit) -> Result<(), ()> {
        self.activities().publish_activity_commit(commit)
    }
    pub(super) async fn retry_native_activity(
        &self,
        admitted: AdmittedSession,
        command: u64,
        activity_key: &str,
    ) -> Result<Option<NativeActivityOutcome>, NativeActivityError> {
        self.activities()
            .retry_native_activity(admitted, command, activity_key)
            .await
    }

    /// Boss wire payload remains bound to its original source command when
    /// the two literal onUseExtra callbacks are evaluated under native owners.
    pub(super) async fn enter_native_boss_activity(
        &self,
        request: ActivityEnterRequest,
        wire: [u8; 32],
    ) -> Result<NativeActivityOutcome, NativeActivityError> {
        self.enter_native_activity_inner(request, true, None, Some(wire))
            .await
    }

    pub(super) async fn enter_native_soulpit(
        &self,
        request: ActivityEnterRequest,
        entry: crate::durability::soulpit::SoulpitEntryRequest,
    ) -> Result<NativeActivityOutcome, ()> {
        self.enter_native_activity_inner(request, false, Some(entry), None)
            .await
            .map_err(|_| ())
    }
    pub(super) async fn retry_native_soulpit(
        &self,
        admitted: AdmittedSession,
        command: u64,
        intent: &[u8],
    ) -> Result<Option<NativeActivityOutcome>, ()> {
        self.activities()
            .retry_native_soulpit(admitted, command, intent)
            .await
    }
}

include!("native_activity/prepare.rs");

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn finish_native_activity(
        &self,
        pending: Arc<tokio::sync::Mutex<NativeActivityAttempt<'a>>>,
    ) -> Result<NativeActivityOutcome, NativeActivityError> {
        use NativeActivityError::{Durable, Stage};
        let mut attempt = pending.lock().await;
        if let Some(outcome) = &attempt.outcome {
            return Ok(outcome.clone());
        }
        let source = attempt.source.clone();
        let destination = attempt.destination.clone();
        let source_view = self.runtime_view(&source);
        let destination_view = self.runtime_view(&destination);
        // The sources lose their fence with the commit. A script may have come to owe something
        // since the preparation; it is paid first, while the list still takes the save.
        if attempt.receipt.is_none() {
            let moving: Vec<_> = attempt
                .sources
                .iter()
                .map(|source| source.game_session_id)
                .collect();
            source_view
                .settle_moving_sessions(&moving)
                .await
                .map_err(Stage)?;
        }
        // Before the lanes and the slots, because the save of the list needs them.
        let leavers: Vec<_> = attempt
            .request
            .participants
            .iter()
            .map(|participant| participant.source)
            .collect();
        let leaving = source_view
            .leave_list(leavers, super::list_end::LEFT_WITHIN)
            .await
            .ok_or(Stage("finish_list_save"))?;
        // Shared-XP settlement acquires its lane before recipient revisions.
        // Both scope lanes must precede every participant slot here as well.
        let source_first = ScopeKey::new(source.scope, source.generation)
            < ScopeKey::new(destination.scope, destination.generation);
        let (_first_lane, _second_lane) = if source_first {
            (
                source
                    .lane
                    .acquire()
                    .await
                    .map_err(|_| Stage("finish_source_lane"))?,
                destination
                    .lane
                    .acquire()
                    .await
                    .map_err(|_| Stage("finish_destination_lane"))?,
            )
        } else {
            (
                destination
                    .lane
                    .acquire()
                    .await
                    .map_err(|_| Stage("finish_destination_lane"))?,
                source
                    .lane
                    .acquire()
                    .await
                    .map_err(|_| Stage("finish_source_lane"))?,
            )
        };
        let mut slots = Vec::new();
        for participant in &attempt.request.participants {
            slots.push(
                self.revision_sequencer
                    .acquire(participant.source.character_id)
                    .await,
            );
        }
        if attempt.receipt.is_none() {
            // Refresh each independent account and finish its publication cleanup
            // before requesting another: the publication lane is exclusive.
            // Clearing checkpoints retains accepted S2 facts; the group writer
            // still locks and verifies every participant's current guards.
            let mut accounts: Vec<_> = attempt
                .sources
                .iter()
                .map(|source| {
                    source
                        .controller
                        .map(|controller| controller.account_id)
                        .ok_or(Stage("account_controller"))
                })
                .collect::<Result<_, _>>()?;
            accounts.sort_unstable();
            accounts.dedup();
            refresh_activity_accounts(self.evidence, self.root, self.holder, &accounts)
                .await
                .map_err(|_| Stage("account_evidence"))?;
            #[cfg(test)]
            if attempt.soulpit.is_some() {
                eprintln!("SRX3_SOULPIT HANDOFF_STAGE evidence_held_durable_enter");
            }
            let owner = ActivityHandoffOwner::new(self.root.clone());
            let result = if let Some(entry) = &attempt.soulpit {
                let native = self
                    .active_generation
                    .and_then(crate::content::ActiveGeneration::native_gameplay)
                    .ok_or(Stage("soulpit_content"))?;
                let source_permit = if source_first {
                    &_first_lane
                } else {
                    &_second_lane
                };
                owner
                    .enter_soulpit(
                        self.character,
                        self.holder,
                        source_permit,
                        attempt.request.clone(),
                        entry,
                        native,
                    )
                    .await
            } else if attempt.boss_room {
                owner
                    .enter_boss_room_with_premium(
                        self.character,
                        self.holder,
                        attempt.request.clone(),
                        &self.premium_coordinator,
                    )
                    .await
            } else {
                owner
                    .enter(self.character, self.holder, attempt.request.clone())
                    .await
            };
            #[cfg(test)]
            if attempt.soulpit.is_some() {
                eprintln!("SRX3_SOULPIT HANDOFF_DURABLE_RESULT {result:?}");
            }
            let result = result.map_err(|error| Durable("durable_enter", error))?;
            match result {
                ActivityEnterOutcome::Entered(receipt)
                | ActivityEnterOutcome::Replayed(receipt) => {
                    if !receipt_matches(&attempt.request, &receipt) {
                        return Err(Stage("receipt_mismatch"));
                    }
                    attempt.receipt = Some(receipt);
                }
                ActivityEnterOutcome::Refused(reason) => {
                    let (mut from, mut to) = if source_first {
                        let from = source.runtime.lock().await;
                        let to = destination.runtime.lock().await;
                        (from, to)
                    } else {
                        let to = destination.runtime.lock().await;
                        let from = source.runtime.lock().await;
                        (from, to)
                    };
                    let mut spells = source.states.spell_states.lock().await;
                    let mut attack = source.states.attack.lock().await;
                    from.abort_activity_transfer(&mut to, &mut attempt.physical)
                        .map_err(|_| Stage("abort_transfer"))?;
                    spells.abort_activity_states(&mut attempt.spells);
                    attack.abort_activity_attacks(&mut attempt.attacks);
                    finish_activity_kills(
                        attack.kills(),
                        &mut attempt.kill_marks,
                        ReleaseEnd::Retryable,
                    );
                    let result = NativeActivityOutcome::Refused(reason);
                    attempt.outcome = Some(result.clone());
                    return Ok(result);
                }
            }
        }
        #[cfg(test)]
        if (attempt.soulpit.is_some() && srx3_faults::take_after_soulpit_commit())
            || (attempt.request.activity_key == super::boss_activity::HERALD_BOSS
                && srx3_faults::take_after_herald_commit())
        {
            return Err(Stage("source_after_commit"));
        }
        if attempt
            .boss_pad_prefix
            .as_ref()
            .is_some_and(|prefix| prefix.refusal().is_some())
        {
            return Err(Stage("boss_pad_refusal_after_commit"));
        }
        if !attempt.states_installed {
            let (mut from, mut to) = if source_first {
                let from = source.runtime.lock().await;
                let to = destination.runtime.lock().await;
                (from, to)
            } else {
                let to = destination.runtime.lock().await;
                let from = source.runtime.lock().await;
                (from, to)
            };
            let mut spells = destination.states.spell_states.lock().await;
            let (attack, mut destination_attack) = if source_first {
                let attack = source.states.attack.lock().await;
                let destination_attack = destination.states.attack.lock().await;
                (attack, destination_attack)
            } else {
                let destination_attack = destination.states.attack.lock().await;
                let attack = source.states.attack.lock().await;
                (attack, destination_attack)
            };
            // BossLever creates its source roster only after every pad has
            // qualified and the durable handoff is known. Initialize before
            // publishing the first destination Player; the callback owner
            // retains the actual handoff and each completed birth on retries.
            if let Some(prefix) = attempt.boss_pad_prefix.as_ref()
                && prefix.pads().first().is_some_and(|pad| {
                    pad.kind() == crate::durability::activity_handoff::boss_room::SourceBossLeverExtra::Outburst
                })
            {
                let active = self.active_generation.ok_or(Stage("outburst_activation"))?;
                let native = active.native_gameplay().ok_or(Stage("outburst_content"))?;
                let room = destination_view.effective_rooms().gate_monster_ai().ok_or(Stage("outburst_room"))?;
                let callbacks = spells.native_callbacks.clone();
                callbacks.initialize_outburst_accepted_entry(
                    &mut to, active, room, native,
                    &mut spells.monster_melee.creature_ai, prefix,
                    attempt.request.handoff_id, destination_view.owner_now().get(),
                ).map_err(|_| Stage("outburst_entry"))?;
            }
            if attempt.moved.is_none() {
                let moved = from
                    .commit_activity_transfer(&mut to, &mut attempt.physical)
                    .map_err(|_| Stage("commit_transfer"))?;
                attempt.moved = Some(moved);
            }
            let moved = attempt
                .moved
                .as_ref()
                .ok_or(Stage("missing_transfer"))?
                .clone();
            // No await exposes a destination actor before its existing vitals
            // and cooldowns are installed under the same native owner guard.
            let NativeActivityAttempt {
                spells: held_spells,
                attacks: held_attacks,
                ..
            } = &mut *attempt;
            let attack_commit = destination_attack
                .prepare_activity_attack_commit(held_attacks, &moved)
                .map_err(|_| Stage("prepare_attack_commit"))?;
            spells
                .commit_activity_states(held_spells, &moved)
                .map_err(|_| Stage("commit_spell_states"))?;
            attack_commit.commit();
            attempt.states_installed = true;
            finish_activity_kills(
                attack.kills(),
                &mut attempt.kill_marks,
                ReleaseEnd::Committed,
            );
        }
        let moved = attempt.moved.as_ref().ok_or(Stage("missing_transfer"))?;
        let mut connections = Vec::new();
        connections
            .try_reserve_exact(moved.len())
            .map_err(|_| Stage("reserve_connections"))?;
        for transfer in moved {
            let old = attempt
                .sources
                .iter()
                .find(|source| source.game_session_id == transfer.source_session)
                .copied()
                .ok_or(Stage("missing_source_connection"))?;
            let participant = attempt
                .request
                .participants
                .iter()
                .find(|participant| participant.source.game_session_id == transfer.source_session)
                .ok_or(Stage("missing_transfer_participant"))?;
            let transport = participant
                .destination_transport
                .ok_or(Stage("missing_destination_transport"))?;
            let (current, _) = FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(transfer.destination_session)
                .await
                .map_err(|error| Durable("destination_session_read", error))?;
            let fence = super::item_fence_of(current).ok_or(Stage("destination_item_fence"))?;
            if current.session_state() != GameSessionState::Active
                || current.current_transport() != Some(transport)
                || fence.runtime_scope != destination.scope
                || fence.scope_ownership_generation.get() != destination.generation
                || fence.character_id.as_bytes() != transfer.character_id.as_bytes()
                || fence.character_lease_generation != transfer.destination_lease.generation()
                || fence.connection_generation.get() != 1
            {
                return Err(Stage("destination_session_mismatch"));
            }
            let next = AdmittedSession {
                game_session_id: transfer.destination_session,
                runtime_actor: Some(transfer.destination_actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: Some(ControllerBinding {
                    transport,
                    account_id: old
                        .controller
                        .ok_or(Stage("missing_source_controller"))?
                        .account_id,
                }),
                item_fence: Some(fence),
                continuity: activity_continuity(old.continuity),
                ..old
            };
            source_view
                .transfer_activity_session_state(&destination_view, old, next)
                .await
                .map_err(|_| Stage("transfer_session_state"))?;
            // M18: the transferred quest copy must seed the new session's native
            // death consumer before the activity lanes expose its actor.
            destination_view
                .refresh_grizzly_kill_snapshot(next.game_session_id)
                .await;
            connections.push((old, next));
        }
        // The source sessions are over. A later error is tried again with an empty list.
        leaving.released();
        if attempt.soulpit.is_some() && destination_view.rooms().gate_wire_position().is_some_and(|room|
            room.pinned_activity_source_room() == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Soulpit)) {
            destination_view.activate_soulpit_obelisk().await.map_err(|_| Stage("soulpit_obelisk"))?;
            if attempt.entry_effect_starts.is_none() {
                attempt.entry_effect_starts = Some(
                    destination_view
                        .emit_soulpit_entry_effects(&connections)
                        .await.map_err(|_| Stage("soulpit_entry_effects"))?,
                );
            }
        }
        // onUseExtra belongs to the committed entry, not ready-room birth.
        // All participants are now physically installed. The existing lanes
        // stay held; the data reader must borrow that destination permit.
        let needs_source_entry = {
            let _runtime = destination_view.runtime.lock().await;
            destination_view
                .states
                .spell_states
                .lock()
                .await
                .soul_war_callbacks
                .requires_committed_entry()
        };
        if needs_source_entry {
            let (_, next) = connections
                .first()
                .ok_or(Stage("missing_entry_connection"))?;
            let permit = if source_first {
                &_second_lane
            } else {
                &_first_lane
            };
            let (clock, observed_owner_us) = destination_view
                .current_soul_war_entry_clock_with_permit(
                    permit,
                    next.runtime_actor.ok_or(Stage("missing_entry_actor"))?,
                    next.game_session_id,
                    attempt.request.handoff_id,
                )
                .await
                .map_err(|_| Stage("soul_war_entry_clock_read"))?
                .ok_or(Stage("missing_soul_war_entry_clock"))?;
            let now_us = destination_view.owner_now().get();
            let elapsed_ms = clock
                .elapsed_ms
                .checked_add(
                    now_us
                        .checked_sub(observed_owner_us)
                        .ok_or(Stage("soul_war_entry_clock_regressed"))?
                        / 1_000,
                )
                .ok_or(Stage("soul_war_entry_clock_overflow"))?;
            let mut runtime = destination_view.runtime.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| Stage("soul_war_entry_fence"))?;
            let mut spells = destination_view.states.spell_states.lock().await;
            // A retained physical owner claims this once, including retries
            // after the durable handoff and later participants in the roster.
            spells
                .soul_war_callbacks
                .committed_entry(&mut runtime, now_us, elapsed_ms)
                .map_err(|_| Stage("soul_war_committed_entry"))?;
        }
        if attempt.request.activity_key == super::boss_activity::HERALD_BOSS {
            // Scope handoff clears old party projections. Seed the new scope
            // before the first player can deliver a lethal hit there.
            let permit = if source_first {
                &_second_lane
            } else {
                &_first_lane
            };
            Box::pin(destination_view.seed_herald_party_views(permit, &connections))
                .await
                .map_err(|()| NativeActivityError::Stage("herald_party_views"))?;
        }
        let result = NativeActivityOutcome::Committed(NativeActivityCommit {
            handoff_id: attempt.request.handoff_id,
            deadline_unix_ms: attempt
                .receipt
                .as_ref()
                .map(|receipt| receipt.deadline_unix_ms),
            connections,
            entry_effect_starts: attempt.entry_effect_starts.clone().unwrap_or_default(),
        });
        attempt.outcome = Some(result.clone());
        Ok(result)
    }
}

#[cfg(test)]
pub(in crate::gameplay_transport) mod srx3_faults {
    use std::cell::Cell;
    thread_local! { static AFTER_SOULPIT_COMMIT: Cell<bool> = const { Cell::new(false) }; }
    pub(in crate::gameplay_transport) fn stop_after_soulpit_commit_once() {
        AFTER_SOULPIT_COMMIT.set(true);
    }
    thread_local! { static AFTER_HERALD_COMMIT: Cell<bool> = const { Cell::new(false) }; }

    pub(in crate::gameplay_transport) fn stop_after_herald_commit_once() {
        AFTER_HERALD_COMMIT.set(true);
    }

    pub(super) fn take_after_herald_commit() -> bool {
        AFTER_HERALD_COMMIT.replace(false)
    }

    pub(super) fn take_after_soulpit_commit() -> bool {
        AFTER_SOULPIT_COMMIT.replace(false)
    }
}
