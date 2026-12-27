//! Core part of `gameplay_transport::control_loss`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ConnectionIdentifiers;
use super::*;
use crate::foundation::ControlLossOperationV1;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CONTROL_LOSS_TEST_GRACE_SECONDS: i64;
    pub static LOSS_PUBLICATION_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static LOSS_RECONCILIATION_PROBE: std::sync::Arc<LossReconciliationProbe>;
}

/// Observe real holder misses after hiding only the acknowledgement of a real commit.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct LossReconciliationProbe {
    pub committed: tokio::sync::Notify,
    pub continue_after_commit: tokio::sync::Notify,
    pub commit_acknowledgements: std::sync::atomic::AtomicUsize,
    pub busy_reads: std::sync::atomic::AtomicUsize,
    pub read_failed: tokio::sync::Notify,
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn reconcile_loss_publication(
        &self,
        store: &FreshAdmissionStore,
        original: &ControlLossOperationV1,
        actor: ExactActorRef,
        admitted: Option<AdmittedSession>,
        mut committed: bool,
        refused: ControlLossResult,
    ) -> ControlLossResult {
        let predecessor = original.observation.session;
        let game_session_id = predecessor.current_game_session_id();
        let mark = ControlLossMark {
            epoch: original.observation.loss_epoch.get(),
            grace_deadline: original.observation.original_grace_deadline,
        };
        // Retry the readback and idempotent publication without repeating the
        // durable write or extending the original grace deadline.
        operator_event("event=control_loss_publication stage=entry");
        let mut pending_reported = false;
        loop {
            let mut native_pending = false;
            let reconciliation = store.reconcile_fresh_loss(original).await;
            #[cfg(any(test, feature = "test-support"))]
            if reconciliation
                .as_ref()
                .is_err_and(|error| error.is_holder_unavailable())
                && let Ok(probe) = LOSS_RECONCILIATION_PROBE.try_with(std::sync::Arc::clone)
            {
                probe
                    .busy_reads
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                probe.read_failed.notify_one();
            }
            let current = match reconciliation {
                Ok(FreshLossReconciliation::Committed { current, .. }) => {
                    committed = true;
                    Some(current.current_session)
                }
                // A fenced absence proves noncommit, so the outer lifecycle may
                // observe a new loss. A known commit must never take that path.
                Ok(FreshLossReconciliation::Absent) if !committed => {
                    return ControlLossResult::Unknown;
                }
                Ok(FreshLossReconciliation::Conflict) => return refused,
                Ok(FreshLossReconciliation::Absent) | Err(_) => {
                    // A failed receipt read cannot retain stale authority forever:
                    // independently proven terminality or supersession still ends it.
                    store.try_current_session(game_session_id).await.ok()
                }
            };
            if let Some(current) = current {
                if let Some(result) = retained_loss_ended(original, current) {
                    return result;
                }
                if committed && current.session_state() == GameSessionState::Reconnectable {
                    let mut runtime = self.runtime.lock().await;
                    // A receipt is history. Recheck the actual runtime owner and
                    // exact actor before mirroring its unchanged loss decision.
                    if runtime.owner_fence().is_err() {
                        return ControlLossResult::NotApplicable;
                    }
                    let house = runtime.house_actor_state(actor, game_session_id).ok();
                    let facts = if let Some(house) = &house {
                        if house.scope != current.current_runtime_scope()
                            || house.generation != current.current_scope_generation()
                            || house.lease != current.current_character_lease()
                        {
                            return ControlLossResult::NotApplicable;
                        }
                        runtime.house_player_control_facts(actor, game_session_id)
                    } else {
                        if runtime.binding().runtime_scope() != current.current_runtime_scope()
                            || runtime.binding().scope_generation()
                                != current.current_scope_generation()
                        {
                            return ControlLossResult::NotApplicable;
                        }
                        runtime.player_control_facts(actor, game_session_id)
                    };
                    let Ok(facts) = facts else {
                        return ControlLossResult::NotApplicable;
                    };
                    if facts.placement_identity != original.observation.placement_identity
                        || facts.placement_revision != original.observation.placement_revision
                        || facts.control_loss.is_some_and(|existing| existing != mark)
                    {
                        return ControlLossResult::NotApplicable;
                    }
                    // Resume restores this same actor under the runtime lock.
                    // An earlier durable read cannot fence a newer native transport.
                    let guards = self
                        .states
                        .spell_states
                        .try_lock()
                        .ok()
                        .zip(self.states.attack.try_lock().ok());
                    let Some((mut states, mut attack)) = guards else {
                        drop(runtime);
                        tokio::time::sleep(RECONCILE_BACKOFF).await;
                        continue;
                    };
                    if states.cooldown_transport_generation(actor, game_session_id)
                        > predecessor.current_connection_generation().get()
                    {
                        return ControlLossResult::NotApplicable;
                    }
                    let recorded = if house.is_some() {
                        runtime.record_house_control_loss(actor, game_session_id, mark)
                    } else {
                        runtime.record_control_loss(actor, game_session_id, mark)
                    };
                    if recorded.is_ok() {
                        if let Some(admitted) = admitted {
                            // Publish the mark, detached state and lost connection
                            // in one runtime turn before resume can restore control.
                            if house.is_some() {
                                states.detach_house(&runtime, actor, game_session_id);
                            } else {
                                states.detach(&runtime, actor, game_session_id);
                            }
                            attack.clear_target(actor, game_session_id);
                            let _ = self.states.insert_lost(admitted);
                        }
                        return ControlLossResult::Recorded;
                    }
                    native_pending = true;
                }
            }
            // No runtime/state guard is retained while the holder or native
            // reservation becomes available. Grace keeps the original origin.
            if !pending_reported {
                operator_event(if native_pending {
                    "event=control_loss_publication stage=native_publication kind=pending"
                } else {
                    "event=control_loss_publication stage=loss_readback kind=pending"
                });
                pending_reported = true;
            }
            tokio::time::sleep(RECONCILE_BACKOFF).await;
        }
    }
}

/// Classify only independently current authority, never the retained receipt as live input.
pub fn retained_loss_ended(
    original: &ControlLossOperationV1,
    current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
) -> Option<ControlLossResult> {
    if current.session_state() == GameSessionState::Terminal {
        return Some(ControlLossResult::Terminal);
    }
    let observation = &original.observation;
    let predecessor = observation.session;
    if current.commit() != predecessor.commit()
        || current.current_game_session_id() != predecessor.current_game_session_id()
        || current.current_connection_generation() != predecessor.current_connection_generation()
        || current.current_character_lease() != predecessor.current_character_lease()
        || current.current_runtime_scope() != predecessor.current_runtime_scope()
        || current.current_scope_generation() != predecessor.current_scope_generation()
        || current
            .current_transport()
            .is_some_and(|transport| Some(transport) != predecessor.current_transport())
        || (current.session_state() == GameSessionState::Reconnectable
            && (current.current_transport().is_some()
                || current.current_control_loss_epoch() != Some(observation.loss_epoch)
                || current.current_original_grace_deadline()
                    != Some(observation.original_grace_deadline)))
    {
        return Some(ControlLossResult::NotApplicable);
    }
    None
}

impl AdmissionOwners<'_, '_, '_> {
    /// A timed-out listener may have left the durable decision unpublished.
    /// Recover that decision only for its original controller and exact actor.
    pub async fn retry_loss_publication(
        &self,
        store: &FreshAdmissionStore,
        budget: &AdmissionRetryBudget<'_>,
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        admitted: AdmittedSession,
        cause: ControlLossCauseV1,
    ) -> ControlLossResult {
        let (Some(actor), Some(controller)) = (admitted.runtime_actor, admitted.controller) else {
            return ControlLossResult::NotApplicable;
        };
        let session = current.current_game_session_id();
        if session != admitted.game_session_id
            || current.current_connection_generation().get()
                != admitted.continuity.connection_generation
            || admitted
                .item_fence
                .is_some_and(|fence| item_fence_of(current) != Some(fence))
        {
            return ControlLossResult::NotApplicable;
        }
        let Some(epoch) = current.current_control_loss_epoch() else {
            return ControlLossResult::NotApplicable;
        };
        let original = match budget
            .retry_durability("loss_publication_receipt", async || {
                store.owning_loss(session, epoch).await
            })
            .await
        {
            Ok(Some((original, _))) => original,
            Ok(None) => return ControlLossResult::NotApplicable,
            Err(_) => return ControlLossResult::Unknown,
        };
        if original.observation.session.current_transport() != Some(controller.transport)
            || original.observation.account_presence.account_id()
                != canonical_uuid(&controller.account_id)
            || original.observation.cause != cause
        {
            return ControlLossResult::NotApplicable;
        }
        if let Some(result) = retained_loss_ended(&original, current) {
            return result;
        }
        self.reconcile_loss_publication(
            store,
            &original,
            actor,
            Some(admitted),
            true,
            ControlLossResult::Refused,
        )
        .await
    }
}
