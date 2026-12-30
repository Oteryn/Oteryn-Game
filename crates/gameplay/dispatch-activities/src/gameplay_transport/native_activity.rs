//! The native half of the shared activity handoff.
//!
//! Durable receipts decide whether identities changed. This owner freezes the
//! actual source actors, reserves actual destination slots, and retains both the
//! physical token and the moved live spell state while COMMIT is uncertain. No
//! runtime lock is held across SQL. Cancellation cannot drop an extracted player.

use crate::durability::DurabilityError;
use crate::durability::activity_handoff::{
    ActivityContentPin, ActivityEnterOutcome, ActivityEnterReceipt, ActivityEnterRequest,
    ActivityHandoffOwner, ActivityRefusal,
};
use crate::durability::character_last_position::LastVitals;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ActivityTransferMember, CharacterLease, GameSessionState, MovementLocalPosition,
    RuntimeScopeRefV1,
};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::ScopeKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FirstEntryOutcome, SessionContinuity,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    DrainOutcome, KillReleaseMark, ReleaseEnd, Seal,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    ActivityAttemptKey, NativeActivityAttempt, NativeActivityCommit, NativeActivityOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionOwners, flag_checkout_ref, item_fence_of, respawn_cell_admissible,
};
use std::ops::Deref;
use std::sync::Arc;

#[allow(clippy::result_unit_err)]
/// An error tells whether the durability holder was busy, so nothing was accepted.
pub async fn refresh_activity_accounts(
    source: &oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::FreshEvidenceSource,
    root: &crate::durability::DurabilityRoot,
    node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    accounts: &[[u8; 16]],
) -> Result<(), bool> {
    for account in accounts {
        source
            .refresh_account(
                root,
                node,
                &oteryn_gameplay_dispatch_core::gameplay_transport::canonical_uuid(account),
            )
            .await
            .map_err(|error| {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "activity_account_evidence_unavailable {error}"
                ));
                error.holder_busy()
            })?;
    }
    Ok(())
}

#[derive(Debug)]
pub enum NativeActivityError {
    Stage(&'static str),
    Durable(&'static str, DurabilityError),
}

impl NativeActivityError {
    pub fn diagnostic(&self) -> (&'static str, &'static str) {
        match self {
            Self::Stage(stage) => (stage, "native"),
            Self::Durable(stage, error) => (
                stage,
                match error {
                    error if error.is_holder_unavailable() => "holder_unavailable",
                    DurabilityError::RootPassDeadlineExceeded => "pass_deadline",
                    DurabilityError::InvalidStoredState => "invalid_stored_state",
                    DurabilityError::CommitRejected => "commit_rejected",
                    DurabilityError::CommitTransactionTimeout => "commit_timeout",
                    DurabilityError::CommitOutcomeUnknown => "commit_outcome_unknown",
                    DurabilityError::Database(_) => "database",
                    _ => "unavailable",
                },
            ),
        }
    }
}

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    /// Boss wire payload remains bound to its original source command when
    /// the two literal onUseExtra callbacks are evaluated under native owners.
    pub async fn enter_native_boss_activity(
        &self,
        request: ActivityEnterRequest,
        wire: [u8; 32],
    ) -> Result<NativeActivityOutcome, NativeActivityError> {
        self.enter_native_activity_inner(request, true, None, Some(wire))
            .await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn enter_native_soulpit(
        &self,
        request: ActivityEnterRequest,
        entry: crate::durability::soulpit::SoulpitEntryRequest,
    ) -> Result<NativeActivityOutcome, ()> {
        self.enter_native_activity_inner(request, false, Some(entry), None)
            .await
            .map_err(|_| ())
    }

    #[allow(clippy::result_unit_err)]
    pub async fn prune_refused_activity_attempts(
        &self,
        policy: oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::ActivityRefusalPrune,
    ) -> Result<(), ()> {
        let entries: Vec<_> = self
            .activity_runtimes
            .attempts
            .lock()
            .map_err(|_| ())?
            .iter()
            .filter(|(key, _)| {
                policy.includes(key.session, key.connection_generation, Some(key.command))
            })
            .map(|(key, pending)| (*key, Arc::clone(pending)))
            .collect();
        for (key, pending) in entries {
            let held = pending.lock().await;
            if held.receipt.is_some()
                || !matches!(held.outcome, Some(NativeActivityOutcome::Refused(_)))
            {
                continue;
            }
            let mut entries = self.activity_runtimes.attempts.lock().map_err(|_| ())?;
            if entries
                .get(&key)
                .is_some_and(|current| Arc::ptr_eq(current, &pending))
            {
                entries.remove(&key);
            }
        }
        self.prune_refused_activity_returns(policy).await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn prune_completed_activity_entries(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<(), ()> {
        let entries: Vec<_> = self
            .activity_runtimes
            .attempts
            .lock()
            .map_err(|_| ())?
            .iter()
            .map(|(key, attempt)| (*key, Arc::clone(attempt)))
            .collect();
        for (key, pending) in entries {
            let attempt = pending.lock().await;
            if attempt.destination.scope != scope || attempt.destination.generation != generation {
                continue;
            }
            if attempt.outcome.is_none() {
                return Err(());
            }
            self.activity_runtimes
                .attempts
                .lock()
                .map_err(|_| ())?
                .remove(&key);
        }
        Ok(())
    }

    /// An ended socket can be cancelled after SQL commits and before the wire
    /// barrier is published. Resolve its retained physical attempt before the
    /// ordinary control-loss owner decides which current session actually ended.
    #[allow(clippy::result_unit_err)]
    pub async fn settle_native_activity_connection(
        &self,
        admitted: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        let admitted = self.activity_runtimes.current_connection(admitted);
        let attempts: Vec<_> = self
            .activity_runtimes
            .attempts
            .lock()
            .map_err(|_| ())?
            .values()
            .cloned()
            .collect();
        for pending in attempts {
            let _transition = self.activity_runtimes.transitions.lock().await;
            let belongs = pending.lock().await.sources.iter().any(|source| {
                source.game_session_id == admitted.game_session_id
                    && source.controller == admitted.controller
                    && source.item_fence == admitted.item_fence
            });
            if !belongs {
                continue;
            }
            if let NativeActivityOutcome::Committed(commit) = self
                .finish_native_activity(pending)
                .await
                .map_err(|error| {
                    let (stage, cause) = error.diagnostic();
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                        "event=activity_settle_waits stage={stage} cause={cause}"
                    ));
                })?
            {
                self.publish_activity_commit(&commit)?;
                return Ok(self.activity_runtimes.current_connection(admitted));
            }
            // A prior definite refusal may belong to this same connection.
            // It cannot hide a later retained attempt whose commit is unknown;
            // HashMap iteration order is not a semantic ordering of commands.
        }
        Ok(admitted)
    }

    /// The existing autonomous owner calls this even when the initiating socket
    /// has gone. Only retained attempts are retried; no fresh identities or new
    /// semantic decisions are issued by the retry pass.
    #[allow(clippy::result_unit_err)]
    pub async fn drain_native_activity_attempts(&self) -> Result<(), ()> {
        let mut attempts: Vec<_> = self
            .activity_runtimes
            .attempts
            .lock()
            .map_err(|_| ())?
            .iter()
            .map(|(key, pending)| (*key, Arc::clone(pending)))
            .collect();
        attempts.sort_by_key(|(key, _)| {
            (
                *key.session.as_bytes(),
                key.connection_generation,
                key.command,
            )
        });
        let mut available = true;
        let start = self.background_start("activity-entries", attempts.len());
        let count = attempts.len();
        for index in (start..count).chain(0..start) {
            let pending = Arc::clone(&attempts[index].1);
            let _transition = self.activity_runtimes.transitions.lock().await;
            match self
                .background_unit(
                    "activity-entries",
                    index + 1,
                    self.finish_native_activity(pending),
                )
                .await
            {
                Ok(NativeActivityOutcome::Committed(commit)) => {
                    self.publish_activity_commit(&commit)?
                }
                Ok(NativeActivityOutcome::Refused(_)) => {}
                Err(_) => available = false,
            }
        }
        if available { Ok(()) } else { Err(()) }
    }

    /// Publish only a fully installed durable successor. The connection retains
    /// its source sequence until the generic snapshot barrier has been written.
    #[allow(clippy::result_unit_err)]
    pub fn publish_activity_commit(&self, commit: &NativeActivityCommit) -> Result<(), ()> {
        use oteryn_protocol_oteryn::activity_scope::ActivityScope;
        use oteryn_protocol_oteryn::activity_scope::ActivityScopeSnapshot;
        use oteryn_protocol_oteryn::activity_scope::encode_activity_scope;
        let mut switches = Vec::new();
        switches
            .try_reserve_exact(commit.connections.len())
            .map_err(|_| ())?;
        for &(source, destination) in &commit.connections {
            if destination.controller.is_none() {
                self.activity_runtimes
                    .remember_offline_return(source, destination)?;
                continue;
            }
            let fence = destination.item_fence.ok_or(())?;
            let scope = match fence.runtime_scope {
                RuntimeScopeRefV1::Channel {
                    world_id,
                    channel_id,
                } => ActivityScope::Channel {
                    world: *world_id.as_bytes(),
                    channel: *channel_id.as_bytes(),
                },
                RuntimeScopeRefV1::Instance {
                    world_id,
                    instance_id,
                } => ActivityScope::Instance {
                    world: *world_id.as_bytes(),
                    instance: instance_id,
                },
            };
            let payload = encode_activity_scope(&ActivityScopeSnapshot {
                requires_ack: [source, destination]
                    .iter()
                    .filter_map(|session| session.item_fence)
                    .filter_map(|fence| {
                        self.activity_runtimes
                            .get(fence.runtime_scope, fence.scope_ownership_generation.get())
                    })
                    .any(|owner| {
                        owner.template.as_ref().is_some_and(|template| {
                            template.key == crate::content::soulpit_activity::SOULPIT_TEMPLATE_KEY
                        })
                    }),
                handoff: commit.handoff_id,
                source_session: *source.game_session_id.as_bytes(),
                session: *destination.game_session_id.as_bytes(),
                scope,
                scope_generation: fence.scope_ownership_generation.get(),
                connection_generation: destination.continuity.connection_generation,
                lease_generation: fence.character_lease_generation,
                selection: destination.continuity.selected_capabilities.to_vec(),
            })
            .map_err(|_| ())?;
            switches.push(oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::ActivityConnectionSwitch {
                source,
                destination,
                payload,
                movement_effect_start: commit
                    .entry_effect_starts
                    .iter()
                    .find(|(session, _)| *session == destination.game_session_id)
                    .map(|(_, cursor)| *cursor),
            });
        }
        for switch in switches {
            self.activity_runtimes.stage_switch(switch)?;
        }
        Ok(())
    }

    /// Retry an already retained command before issuing any new server identity.
    /// The command's source connection and content selector remain bound.
    pub async fn retry_native_activity(
        &self,
        admitted: AdmittedSession,
        command: u64,
        activity_key: &str,
    ) -> Result<Option<NativeActivityOutcome>, NativeActivityError> {
        let key = ActivityAttemptKey {
            session: admitted.game_session_id,
            connection_generation: admitted.continuity.connection_generation,
            command,
        };
        let pending = self
            .activity_runtimes
            .attempts
            .lock()
            .map_err(|_| NativeActivityError::Stage("lookup_replay_attempt"))?
            .get(&key)
            .cloned();
        let Some(pending) = pending else {
            return Ok(None);
        };
        let _transition = self.activity_runtimes.transitions.lock().await;
        let attempt = pending.lock().await;
        if attempt.request.activity_key != activity_key
            || !attempt.sources.iter().any(|source| {
                source.game_session_id == admitted.game_session_id
                    && source.controller == admitted.controller
                    && source.item_fence == admitted.item_fence
            })
        {
            return Ok(Some(NativeActivityOutcome::Refused(
                ActivityRefusal::ReplayConflict,
            )));
        }
        drop(attempt);
        self.finish_native_activity(pending).await.map(Some)
    }

    #[allow(clippy::result_unit_err)]
    pub async fn retry_native_soulpit_activity(
        &self,
        admitted: AdmittedSession,
        command: u64,
        intent: &[u8],
    ) -> Result<Option<NativeActivityOutcome>, ()> {
        let key = ActivityAttemptKey {
            session: admitted.game_session_id,
            connection_generation: admitted.continuity.connection_generation,
            command,
        };
        let pending = self
            .activity_runtimes
            .attempts
            .lock()
            .map_err(|_| ())?
            .get(&key)
            .cloned();
        if let Some(pending) = pending {
            let attempt = pending.lock().await;
            if attempt
                .soulpit
                .as_ref()
                .is_none_or(|core| core.intent != intent)
            {
                return Ok(Some(NativeActivityOutcome::Refused(
                    ActivityRefusal::ReplayConflict,
                )));
            }
        }
        self.retry_native_activity(
            admitted,
            command,
            crate::durability::soulpit::SOULPIT_ACTIVITY_KEY,
        )
        .await
        .map_err(|_| ())
    }

    #[allow(clippy::result_unit_err)]
    pub async fn retry_native_soulpit(
        &self,
        admitted: AdmittedSession,
        command: u64,
        intent: &[u8],
    ) -> Result<Option<NativeActivityOutcome>, ()> {
        self.retry_native_soulpit_activity(admitted, command, intent)
            .await
    }
}

include!("native_activity/prepare.rs");

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    /// An entry whose answer was lost may still have committed. Its destination session tells.
    async fn destination_entered(&self, attempt: &NativeActivityAttempt<'a>) -> bool {
        let Some(participant) = attempt
            .request
            .participants
            .first()
            .filter(|_| attempt.enter_issued)
        else {
            return false;
        };
        FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(participant.destination_game_session_id)
            .await
            .is_ok()
    }

    pub async fn finish_native_activity(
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
        let source_host = self.host.runtime_view(&source);
        let source_view = self.view_of(&source_host);
        let destination_host = self.host.runtime_view(&destination);
        let destination_view = self.view_of(&destination_host);
        // The sources lose their fence with the commit. A script may have come to owe something
        // since the preparation; it is paid first, while the list still takes the save.
        // After the commit there is no source left to settle: a repeat would ask an ended
        // session for its fence and never get past it.
        let entered = attempt.receipt.is_some() || self.destination_entered(&attempt).await;
        if !entered {
            let moving: Vec<_> = attempt
                .sources
                .iter()
                .map(|source| source.game_session_id)
                .collect();
            source_view
                .host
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
        let mut leaving = if entered {
            None
        } else {
            Some(
                source_view
                    .host
                    .leave_list(leavers)
                    .await
                    .ok_or(Stage("finish_list_save"))?,
            )
        };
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
                .map_err(|busy| {
                    if busy && attempt.soulpit.is_some() {
                        flag_checkout_ref(&DurabilityError::RootNotReady);
                    }
                    Stage("account_evidence")
                })?;
            #[cfg(any(test, feature = "test-support"))]
            if attempt.soulpit.is_some() {
                eprintln!("SRX3_SOULPIT HANDOFF_STAGE evidence_held_durable_enter");
            }
            let owner = ActivityHandoffOwner::new(self.root.clone());
            attempt.enter_issued = true;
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
            #[cfg(any(test, feature = "test-support"))]
            if attempt.soulpit.is_some() {
                eprintln!("SRX3_SOULPIT HANDOFF_DURABLE_RESULT {result:?}");
            }
            let result = result.map_err(|error| {
                // A refused checkout issued nothing. The USE is parked and resumes this attempt;
                // boss levers answer a busy holder with their own payload.
                if attempt.soulpit.is_some() {
                    flag_checkout_ref(&error);
                }
                Durable("durable_enter", error)
            })?;
            match result {
                ActivityEnterOutcome::Entered(receipt)
                | ActivityEnterOutcome::Replayed(receipt) => {
                    if !receipt_matches(&attempt.request, &receipt) {
                        return Err(Stage("receipt_mismatch"));
                    }
                    attempt.receipt = Some(receipt);
                    // The source sessions are over, whatever the installation still waits for.
                    if let Some(leaving) = leaving.take() {
                        leaving.released();
                    }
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
        #[cfg(any(test, feature = "test-support"))]
        if (attempt.soulpit.is_some() && srx3_faults::take_after_soulpit_commit())
            || (attempt.request.activity_key == H::HERALD_BOSS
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
                .map_err(|error| {
                    // The entry is committed and kept in the attempt, so the parked USE goes on
                    // from here once the holder is free.
                    if attempt.soulpit.is_some() {
                        flag_checkout_ref(&error);
                    }
                    Durable("destination_session_read", error)
                })?;
            let fence = item_fence_of(current).ok_or(Stage("destination_item_fence"))?;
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
                .host
                .refresh_grizzly_kill_snapshot(next.game_session_id)
                .await;
            connections.push((old, next));
        }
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
                .host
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
        if attempt.request.activity_key == H::HERALD_BOSS {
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

/// Called with runtime, live state and attack guards held, after pre-draining all
/// principals. A queued or in-flight shared reward makes preparation retryable.
#[allow(clippy::result_unit_err)]
pub fn seal_activity_kills(
    queue: &oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSettlementQueue,
    members: &[ActivityTransferMember],
) -> Result<Vec<KillReleaseMark>, ()> {
    if members.iter().any(|member| {
        !queue
            .proficiency_principals(member.source_session)
            .is_empty()
    }) {
        return Err(());
    }
    let mut marks = Vec::new();
    marks.try_reserve_exact(members.len()).map_err(|_| ())?;
    for member in members {
        match queue.seal((member.source_session, member.source_lease.generation())) {
            Seal::Sealed(mark) if queue.commit_point(mark) => marks.push(mark),
            _ => {
                finish_activity_kills(queue, &mut marks, ReleaseEnd::Retryable);
                return Err(());
            }
        }
    }
    Ok(marks)
}

pub fn finish_activity_kills(
    queue: &oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSettlementQueue,
    marks: &mut Vec<KillReleaseMark>,
    end: ReleaseEnd,
) {
    for mark in marks.drain(..) {
        mark.settle(queue, end);
        if end == ReleaseEnd::Committed {
            mark.forget(queue);
        }
    }
}

pub fn boss_room_native_ready(
    runtime: &crate::foundation::ChannelRuntimeV1,
    definition: &crate::durability::activity_handoff::boss_room::BossRoomDefinition,
) -> bool {
    let Ok(census) = runtime.positioned_actor_census() else {
        return false;
    };
    if census.iter().any(|(_, _, session)| session.is_some()) {
        return false;
    }
    census.iter().any(|(actor, position, session)| {
        let cell = position.position();
        session.is_none()
            && (cell.x, cell.y, cell.floor)
                == (
                    definition.boss_position.x,
                    definition.boss_position.y,
                    definition.boss_position.floor,
                )
            && runtime.companion_snapshot(*actor).is_ok_and(|snapshot| {
                runtime.activity_boss_ready(&snapshot, &definition.boss_creature_key)
            })
    })
}

pub fn receipt_matches(request: &ActivityEnterRequest, receipt: &ActivityEnterReceipt) -> bool {
    receipt.handoff_id == request.handoff_id
        && receipt.destination_scope == request.destination_scope
        && receipt.destination_generation == request.destination_generation
        && receipt.participants.len() == request.participants.len()
        && request.participants.iter().all(|participant| {
            receipt.participants.iter().any(|row| {
                row.character_id.as_bytes() == participant.source.character_id.as_bytes()
                    && row.source_game_session_id == participant.source.game_session_id
                    && row.destination_game_session_id == participant.destination_game_session_id
                    && row.destination_transport == participant.destination_transport
                    && Some(row.destination_lease_generation)
                        == participant.source.character_lease_generation.checked_add(1)
                    && row.destination_cell == participant.destination_cell
                    && row.exit_cell == participant.exit_position.cell
            })
        })
}

pub fn activity_continuity(source: SessionContinuity) -> SessionContinuity {
    SessionContinuity {
        selected_capabilities: source.selected_capabilities,
        achievement_notice_revision: source.achievement_notice_revision.map(|_| 0),
        gameplay_idle: source.gameplay_idle,
        server_message_revision: source.server_message_revision,
        server_motd_sent: source.server_motd_sent,
        server_save_revision: source.server_save_revision,
        server_save_sent: source.server_save_sent,
        ..SessionContinuity::FRESH
    }
}

/// Stops one entry right after its commit, for the tests of the retry.
#[cfg(any(test, feature = "test-support"))]
pub mod srx3_faults {
    use std::cell::Cell;
    thread_local! { static AFTER_SOULPIT_COMMIT: Cell<bool> = const { Cell::new(false) }; }
    pub fn stop_after_soulpit_commit_once() {
        AFTER_SOULPIT_COMMIT.set(true);
    }
    thread_local! { static AFTER_HERALD_COMMIT: Cell<bool> = const { Cell::new(false) }; }

    pub fn stop_after_herald_commit_once() {
        AFTER_HERALD_COMMIT.set(true);
    }

    pub(super) fn take_after_herald_commit() -> bool {
        AFTER_HERALD_COMMIT.replace(false)
    }

    pub(super) fn take_after_soulpit_commit() -> bool {
        AFTER_SOULPIT_COMMIT.replace(false)
    }
}
