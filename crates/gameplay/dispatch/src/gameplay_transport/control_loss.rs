use super::*;
use crate::foundation::ControlLossOperationV1;

#[cfg(test)]
tokio::task_local! {
    pub(super) static CONTROL_LOSS_TEST_GRACE_SECONDS: i64;
    pub(super) static LOSS_PUBLICATION_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static LOSS_RECONCILIATION_PROBE: std::sync::Arc<LossReconciliationProbe>;
}

/// Observe real holder misses after hiding only the acknowledgement of a real commit.
#[cfg(test)]
#[derive(Default)]
pub(super) struct LossReconciliationProbe {
    pub committed: tokio::sync::Notify,
    pub continue_after_commit: tokio::sync::Notify,
    pub commit_acknowledgements: std::sync::atomic::AtomicUsize,
    pub busy_reads: std::sync::atomic::AtomicUsize,
    pub read_failed: tokio::sync::Notify,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn lose_control_for_cause(
        &self,
        admitted: AdmittedSession,
        wait: Duration,
        reset: Option<&crate::durability::world_reset::RetiringWorldReset>,
    ) -> ControlLossResult {
        let Some(actor) = admitted.runtime_actor else {
            return ControlLossResult::NotApplicable;
        };
        let Some(controller) = admitted.controller else {
            return self.recorded_activity_control_loss(admitted).await;
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        let current = self.activity_runtimes.current_connection(admitted);
        if current.game_session_id != admitted.game_session_id
            || current.item_fence != admitted.item_fence
        {
            return ControlLossResult::Unknown;
        }
        if let Some(result) = Box::pin(self.finish_kept_logout(admitted, controller)).await {
            return result;
        }
        let cause = reset.map_or(ControlLossCauseV1::AuthoritativeUnexpectedLoss, |reset| {
            reset.loss_cause()
        });
        self.commit_loss_cause(
            admitted.game_session_id,
            actor,
            controller,
            cause,
            Some(admitted),
        )
        .await
    }

    /// A server-owned return can carry an already recorded loss to a fresh
    /// origin session. Reuse its exact durable epoch and native mark; this is
    /// not a new loss observation and never invents a live transport.
    async fn recorded_activity_control_loss(&self, admitted: AdmittedSession) -> ControlLossResult {
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return ControlLossResult::NotApplicable;
        };
        if admitted.controller.is_some() || self.activity_runtimes.account_for(admitted).is_none() {
            return ControlLossResult::NotApplicable;
        }
        let Ok(budget) =
            AdmissionRetryBudget::for_foreground_root(&admitted.game_session_id, self.root)
        else {
            return ControlLossResult::Unknown;
        };
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let Ok((current, _)) = budget
            .retry_durability("activity_loss_session", async || {
                store.current_session_at(admitted.game_session_id).await
            })
            .await
        else {
            return ControlLossResult::Unknown;
        };
        if current.session_state() == GameSessionState::Terminal {
            return ControlLossResult::Terminal;
        }
        if item_fence_of(current) != Some(fence)
            || current.session_state() != GameSessionState::Reconnectable
            || current.current_transport().is_some()
        {
            return ControlLossResult::NotApplicable;
        }
        let (Some(epoch), Some(deadline)) = (
            current.current_control_loss_epoch(),
            current.current_original_grace_deadline(),
        ) else {
            return ControlLossResult::Refused;
        };
        let runtime = self.runtime.lock().await;
        if runtime.owner_fence().is_err()
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
        {
            return ControlLossResult::Refused;
        }
        let Ok(facts) = runtime.player_control_facts(actor, admitted.game_session_id) else {
            return ControlLossResult::Unknown;
        };
        if facts.control_loss
            != Some(ControlLossMark {
                epoch: epoch.get(),
                grace_deadline: deadline,
            })
        {
            return ControlLossResult::Unknown;
        }
        drop(runtime);
        if self.states.insert_lost(admitted).is_err() {
            return ControlLossResult::Unknown;
        }
        ControlLossResult::Recorded
    }

    #[cfg(test)]
    pub(super) async fn commit_control_loss(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        controller: ControllerBinding,
    ) -> ControlLossResult {
        self.commit_loss_cause(
            session,
            actor,
            controller,
            ControlLossCauseV1::AuthoritativeUnexpectedLoss,
            None,
        )
        .await
    }
    async fn commit_loss_cause(
        &self,
        game_session_id: GameSessionId,
        actor: ExactActorRef,
        controller: ControllerBinding,
        cause: ControlLossCauseV1,
        admitted: Option<AdmittedSession>,
    ) -> ControlLossResult {
        if self
            .states
            .fence_holders
            .finishing_logout(game_session_id)
            .is_some()
        {
            return ControlLossResult::Unknown;
        }
        let Ok(budget) = AdmissionRetryBudget::for_foreground_root(&game_session_id, self.root)
        else {
            return ControlLossResult::Unknown;
        };
        let store = FreshAdmissionStore::from_root(self.root.clone())
            .with_house_lifecycle_owner(self.holder);
        // LOGOUT-WIRE-1 (§1.6): a session already TERMINAL ended in a release whose
        // acknowledgement was lost; the lifecycle reconciles it (`reconcile_terminal`).
        match budget
            .retry_durability("loss_session", async || {
                store.try_current_session(game_session_id).await
            })
            .await
        {
            Ok(current) if current.session_state() == GameSessionState::Terminal => {
                return ControlLossResult::Terminal;
            }
            Ok(current) if current.session_state() == GameSessionState::Reconnectable => {
                let Some(admitted) = admitted else {
                    return ControlLossResult::NotApplicable;
                };
                return self
                    .retry_loss_publication(&store, &budget, current, admitted, cause)
                    .await;
            }
            Ok(_) => {}
            Err(_) => return ControlLossResult::Unknown,
        }
        // Ground and tomb USE reservations own the slot needed to mark control loss.
        if !self
            .reconcile_reserved_uses_before_control_loss(game_session_id)
            .await
        {
            return ControlLossResult::Unknown;
        }
        if !self
            .reconcile_spells_before_control_loss(actor, game_session_id)
            .await
        {
            return ControlLossResult::Unknown;
        }
        // Loss is timed on the durable owner's clock, the same clock that
        // samples the final decision time.
        let Ok((session, now)) = budget
            .retry_durability("loss_session_time", async || {
                store.current_session_at(game_session_id).await
            })
            .await
        else {
            return ControlLossResult::Unknown;
        };
        // A logout whose commit became visible during the spell reconciliation is the same
        // lost-acknowledgement release.
        if session.session_state() == GameSessionState::Terminal {
            return ControlLossResult::Terminal;
        }
        // Only this controller's still-ACTIVE, never-lost session: a replaced, released or
        // already reconnectable session is not this connection's to lose.
        let owned_house = {
            let runtime = self.runtime.lock().await;
            runtime
                .house_actor_state(actor, game_session_id)
                .ok()
                .is_some_and(|house| {
                    house.scope == session.current_runtime_scope()
                        && house.generation == session.current_scope_generation()
                        && house.lease == session.current_character_lease()
                })
        };
        if session.session_state() != GameSessionState::Active
            || session.current_transport() != Some(controller.transport)
            || (!owned_house && session.current_runtime_scope() != actor.runtime_scope())
        {
            return ControlLossResult::NotApplicable;
        }
        // LOGOUT-WIRE-1 (§1.6): the client never received `ACCEPTED`, so an unknown logout of
        // this still-ACTIVE session is an ordinary loss of its transport. The fence the logout
        // kept is lifted and its kill marks are released before the loss is recorded.
        self.lift_kept_logout(game_session_id, actor).await;
        // Close new paid callbacks under the World turn before settling old ones.
        // A party member cannot be admitted to another charge while this loss commits.
        let paid_close = {
            let _runtime = self.runtime.lock().await;
            self.states
                .quest_callbacks
                .begin_paid_callback_close(game_session_id)
        };
        let Some(_paid_close) = paid_close else {
            return ControlLossResult::Unknown;
        };
        if !self.settle_paid_quest_callbacks(game_session_id).await
            || !self.end_door_calls(game_session_id).await
        {
            return ControlLossResult::Unknown;
        }
        // This controller may have resumed a lost session: its loss opens the next epoch
        // and retains the resumed one's history, read from the durable receipts. A resumed
        // session with proven missing or invalid history is released (`ResumedHistory`);
        // an unreadable history stays unknown so the listener retries.
        let (history, protection) = match session.current_control_loss_epoch() {
            None if session.current_game_session_id() != session.commit().game_session_id() => {
                match budget
                    .retry_durability("loss_activity_origin", async || {
                        store.activity_loss_origin(game_session_id).await
                    })
                    .await
                {
                    Ok(Some(
                        history @ ControlLossHistoryV1::ActivityOrigin {
                            protection: retained,
                            ..
                        },
                    )) => {
                        // The handoff inherits the source entitlement and its
                        // original deadline. Enter/return never rearms it.
                        (history, retained)
                    }
                    Ok(_) | Err(crate::durability::DurabilityError::InvalidStoredState) => {
                        return ControlLossResult::Refused;
                    }
                    Err(_) => return ControlLossResult::Unknown,
                }
            }
            None => (
                ControlLossHistoryV1::FreshOrigin,
                RecoveryProtectionContinuityV1 {
                    usage: RecoveryProtectionUseV1::Unused {
                        entitlement_generation: 1,
                    },
                    rearm: RecoveryProtectionRearmV1::NotRearmed {
                        generation: 1,
                        stable_control_started_at: None,
                        accepted_deadline: None,
                    },
                },
            ),
            Some(_) => match budget
                .retry_durability("loss_resumed_history", async || {
                    store.resumed_history(game_session_id).await
                })
                .await
            {
                Ok(Some(
                    history @ ControlLossHistoryV1::Resumed {
                        protection: retained,
                        ..
                    },
                )) => (history, retained),
                Ok(None) => match budget
                    .retry_durability("loss_transferred_history", async || {
                        store.transferred_loss_history(game_session_id).await
                    })
                    .await
                {
                    Ok(Some(
                        history @ ControlLossHistoryV1::ScopeTransfer {
                            protection: retained,
                            ..
                        },
                    )) => (history, retained),
                    Ok(_) | Err(crate::durability::DurabilityError::InvalidStoredState) => {
                        return ControlLossResult::ResumedHistory;
                    }
                    Err(_) => return ControlLossResult::Unknown,
                },
                Ok(_) | Err(crate::durability::DurabilityError::InvalidStoredState) => {
                    return ControlLossResult::ResumedHistory;
                }
                Err(_) => return ControlLossResult::Unknown,
            },
        };
        // A refused loss must not strand a resumed session ACTIVE on its dead transport.
        let refused = if matches!(history, ControlLossHistoryV1::Resumed { .. }) {
            ControlLossResult::ResumedHistory
        } else {
            ControlLossResult::Refused
        };
        let next_epoch = match &history {
            ControlLossHistoryV1::FreshOrigin | ControlLossHistoryV1::ActivityOrigin { .. } => {
                Some(1)
            }
            ControlLossHistoryV1::ScopeTransfer { entry_epoch, .. } => {
                entry_epoch.get().checked_add(1)
            }
            ControlLossHistoryV1::Resumed { budget, .. } => budget.epoch().get().checked_add(1),
        };
        let grace_seconds = SAME_SESSION_GRACE_SECONDS;
        #[cfg(test)]
        let grace_seconds = CONTROL_LOSS_TEST_GRACE_SECONDS
            .try_with(|seconds| *seconds)
            .unwrap_or(grace_seconds);
        let (Some(grace_deadline), Some(next_epoch)) = (now.checked_add(grace_seconds), next_epoch)
        else {
            return ControlLossResult::Unknown;
        };
        let (Ok(epoch), Ok(account_presence)) = (
            ControlLossEpochRefV1::new(next_epoch),
            AccountPresenceClaimV1::new(
                &canonical_uuid(&controller.account_id),
                session.commit().character_id(),
            ),
        ) else {
            return refused;
        };
        let observation = {
            let runtime = self.runtime.lock().await;
            if self.has_pending_paid_quest_callback(game_session_id) {
                return ControlLossResult::Unknown;
            }
            let facts = if owned_house {
                let Ok(house) = runtime.house_actor_state(actor, game_session_id) else {
                    return refused;
                };
                if house.scope != session.current_runtime_scope()
                    || house.generation != session.current_scope_generation()
                    || house.lease != session.current_character_lease()
                {
                    return refused;
                }
                runtime.house_player_control_facts(actor, game_session_id)
            } else {
                runtime.player_control_facts(actor, game_session_id)
            };
            let Ok(facts) = facts else {
                return refused;
            };
            if facts.control_loss.is_some() {
                return ControlLossResult::NotApplicable;
            }
            let source_revision = runtime.binding().source_revision();
            ControlLossObservationV1 {
                source_authority: session.current_runtime_scope(),
                source_revision,
                accepted_source_revision: source_revision,
                decision_identity: epoch,
                accepted_decision_identity: epoch,
                observed_at: now,
                session,
                account_presence,
                placement_identity: facts.placement_identity,
                placement_revision: facts.placement_revision,
                actor_present: true,
                runtime_ready: true,
                cause,
                loss_epoch: epoch,
                loss_origin: now,
                original_grace_deadline: grace_deadline,
                history,
                protection,
            }
        };
        let source = std::sync::Arc::new(ChannelOwnedLossSource(observation));
        let Ok(authorization) =
            ControlLossAuthorizationV1::authorize(source.as_ref(), game_session_id, now)
        else {
            return refused;
        };
        let mut flow = ControlLossFlowV1::begin(authorization);
        let Ok(request) = flow.take_request() else {
            return refused;
        };
        let request = std::sync::Arc::new(request);
        let outcome = store
            .commit_fresh_loss(request.clone(), source.clone())
            .await;
        #[cfg(test)]
        let outcome = if matches!(outcome, Ok(ControlLossOutcomeV1::Committed { .. }))
            && let Ok(probe) = LOSS_RECONCILIATION_PROBE.try_with(std::sync::Arc::clone)
        {
            probe
                .commit_acknowledgements
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            probe.committed.notify_one();
            probe.continue_after_commit.notified().await;
            Ok(ControlLossOutcomeV1::Ambiguous)
        } else {
            outcome
        };
        let committed = match outcome {
            Ok(ControlLossOutcomeV1::Committed { .. }) => true,
            Ok(ControlLossOutcomeV1::Rejected) => return refused,
            Ok(ControlLossOutcomeV1::Ambiguous) | Err(_) => false,
        };
        #[cfg(test)]
        if let Ok(barrier) = LOSS_PUBLICATION_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        self.reconcile_loss_publication(
            &store,
            request.operation(),
            actor,
            admitted,
            committed,
            refused,
        )
        .await
    }

    /// A timed-out listener may have left the durable decision unpublished.
    /// Recover that decision only for its original controller and exact actor.
    async fn retry_loss_publication(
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

    async fn reconcile_loss_publication(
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
            #[cfg(test)]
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
fn retained_loss_ended(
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
