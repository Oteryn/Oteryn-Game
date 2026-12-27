//! The native half of the shared activity handoff.
//!
//! Durable receipts decide whether identities changed. This owner freezes the
//! actual source actors, reserves actual destination slots, and retains both the
//! physical token and the moved live spell state while COMMIT is uncertain. No
//! runtime lock is held across SQL. Cancellation cannot drop an extracted player.

use crate::durability::DurabilityError;
use crate::durability::activity_handoff::{
    ActivityEnterReceipt, ActivityEnterRequest, ActivityRefusal,
};
use crate::foundation::{ActivityTransferMember, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, SessionContinuity,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    KillReleaseMark, ReleaseEnd, Seal,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    ActivityAttemptKey, NativeActivityCommit, NativeActivityOutcome,
};
use std::sync::Arc;

#[allow(clippy::result_unit_err)]
pub async fn refresh_activity_accounts(
    source: &oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::FreshEvidenceSource,
    root: &crate::durability::DurabilityRoot,
    node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    accounts: &[[u8; 16]],
) -> Result<(), ()> {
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
                ))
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

impl<'a, 'f, 's, H: ActivitiesHost<'a>> ActivitiesOwner<'_, 'a, 'f, 's, H> {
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
                .host
                .finish_native_activity(pending)
                .await
                .map_err(|_| ())?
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
                    self.host.finish_native_activity(pending),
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
        self.host.finish_native_activity(pending).await.map(Some)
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
