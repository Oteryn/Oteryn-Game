//! Core part of `gameplay_transport::composed_admission::admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// The current assignment still names this node incarnation and matches
    /// the exact committed assignment this runtime was composed from.
    pub async fn reserve_precondition(&self) -> Result<(), AdmissionRefusal> {
        use AdmissionRefusal::{Rejected, Unavailable};
        if self
            .current_assignment_precondition()
            .await
            .map_err(|_| Unavailable)?
        {
            Ok(())
        } else {
            Err(Rejected)
        }
    }

    pub(super) async fn current_assignment_precondition(
        &self,
    ) -> Result<bool, crate::durability::runtime_scope_assignment::AssignmentError> {
        let scope = RuntimeScopeRefV1::channel(self.world_id, self.channel_id);
        let assignment = self.root.read_runtime_scope_assignment(scope).await?;
        Ok(self.assignment_is_current(assignment).await)
    }

    pub async fn assignment_is_current(
        &self,
        assignment: Option<crate::durability::runtime_scope_assignment::RuntimeScopeAssignment>,
    ) -> bool {
        let Some(assignment) = assignment else {
            return false;
        };
        let fact = self.holder.fact();
        let binding = self.runtime.lock().await.binding();
        assignment.state == AssignmentState::Assigned
            && assignment.holder == Some(fact)
            && binding.matches_committed_assignment(
                self.world_id,
                self.channel_id,
                fact.node_id(),
                fact.registration_revision(),
                assignment.ownership_generation,
                assignment.source_revision,
                &assignment.decision_identity,
            )
    }

    pub async fn rollback_runtime_player(
        &self,
        reservation: PlayerActorReservation,
    ) -> Result<(), AdmissionRefusal> {
        self.runtime
            .lock()
            .await
            .rollback_definitely_uncommitted(reservation)
            .map_err(|_| AdmissionRefusal::Unavailable)
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// The same comparison for a first entry, from a read connection. The admission commit
    /// proved the assignment under its locks, and every later write proves it again.
    pub async fn observed_assignment_precondition(
        &self,
    ) -> Result<bool, crate::durability::runtime_scope_assignment::AssignmentError> {
        let scope = RuntimeScopeRefV1::channel(self.world_id, self.channel_id);
        let assignment = self.root.observe_runtime_scope_assignment(scope).await?;
        Ok(self.assignment_is_current(assignment).await)
    }

    /// Whether this channel is still the one to reserve on. The admission commit proves the
    /// assignment again under its locks, so this read stays off the write connection, and a
    /// busy one repeats this read instead of the whole admission round before it.
    async fn reservation_precondition(
        &self,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), AdmissionRefusal> {
        loop {
            match self.observed_assignment_precondition().await {
                Ok(true) => return Ok(()),
                Ok(false) => return Err(AdmissionRefusal::Rejected),
                Err(_) => {
                    let busy = AdmissionRefusal::Unavailable;
                    if !budget.retries_unavailable(busy).await {
                        return Err(busy);
                    }
                }
            }
        }
    }

    /// Commit the reserved actor of a fresh admission. S15a: the commit starts Crystal's login
    /// protection on the owner clock (`protocolgame.cpp:834` sets `lastLoad` on login), so
    /// monsters skip the new player for `loginProtectionPeriod` (10 s, `config.lua.dist:61`).
    pub async fn commit_runtime_player(
        &self,
        reservation: PlayerActorReservation,
    ) -> Result<ExactActorRef, AdmissionRefusal> {
        let mut runtime = self.runtime.lock().await;
        let now = self.owner_now().get();
        let actor = runtime
            .commit_fresh_session_at(reservation, now)
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        drop(runtime);
        log_monster_target_protection_start("fresh_login", now);
        Ok(actor)
    }

    /// Committed proves the exact current session belongs to this socket.
    /// Absent, conflict and rejected owner checks prove noncommit. A
    /// committed receipt whose session this socket no longer owns is durable,
    /// so its reservation is kept. Repeated read failures remain unknown.
    pub async fn reconcile_fresh(
        &self,
        game_session_id: GameSessionId,
        transport: AuthenticatedTransportRefV1,
        read: impl AsyncFn() -> Result<FreshReconciliation, crate::durability::DurabilityError>,
    ) -> ReconciliationDisposition {
        let budget = AdmissionRetryBudget::for_root(&game_session_id, self.root);
        let mut storage_failures = 0;
        loop {
            match read().await {
                Ok(FreshReconciliation::Committed(snapshot)) => {
                    return if owns_fresh_session(
                        snapshot.current_session,
                        game_session_id,
                        transport,
                    ) {
                        ReconciliationDisposition::Committed
                    } else {
                        ReconciliationDisposition::DurableNotOwned
                    };
                }
                Ok(FreshReconciliation::Absent) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::Unavailable,
                    );
                }
                Ok(FreshReconciliation::Conflict) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::Classified(
                            FoundationProtocolError::AdmissionGrantReplayed,
                        ),
                    );
                }
                Ok(FreshReconciliation::RejectedStaleAuthority) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::Unavailable,
                    );
                }
                Ok(FreshReconciliation::RejectedPremiumRequired(trigger)) => {
                    return ReconciliationDisposition::DefinitelyNotCurrent(
                        AdmissionRefusal::PremiumRequired(trigger),
                    );
                }
                // A busy holder has not read the receipt. In particular, a pass that
                // outlasts the old five-read/800 ms window cannot turn a committed
                // winner into Unknown (and a silent admission refusal). Wait for the
                // holder within the same bounded recovery window as fresh entry.
                Err(error) if error.is_holder_unavailable() => {
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return ReconciliationDisposition::Unknown;
                    }
                }
                Err(_) => {
                    storage_failures += 1;
                    if storage_failures >= RECONCILE_ATTEMPTS {
                        return ReconciliationDisposition::Unknown;
                    }
                    if connection::join_leaf_wait(
                        std::time::Duration::ZERO,
                        tokio::time::sleep(RECONCILE_BACKOFF),
                    )
                    .await
                    .is_none()
                        || crate::durability::holder_deadline()
                            .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
                    {
                        return ReconciliationDisposition::Unknown;
                    }
                }
            }
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// Reserve against the active runtime's capacity queue after grant authentication.
    pub async fn reserve_runtime_player(
        &self,
        game_session_id: GameSessionId,
        queue_key: [u8; 32],
        account: [u8; 16],
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<PlayerActorReservation, AdmissionRefusal> {
        self.reservation_precondition(budget).await?;
        let premium = if !self.premium_only && self.premium_coordinator.is_some() {
            {
                let mut runtime = self.runtime.lock().await;
                if let Some(reservation) = self
                    .states
                    .admission_queue
                    .lock()
                    .map_err(|_| AdmissionRefusal::Unavailable)?
                    .try_reserve_unqueued(
                        &mut runtime,
                        game_session_id,
                        std::time::Instant::now(),
                    )?
                {
                    return Ok(reservation);
                }
            }
            let premium = self
                .queue_premium_current(account, game_session_id, budget.deadline)
                .await;
            if tokio::time::Instant::now() >= budget.deadline {
                return Err(AdmissionRefusal::Unavailable);
            }
            self.reservation_precondition(budget).await?;
            premium
        } else {
            // A Premium-only channel has already checked entitlement for this attempt.
            self.premium_only
        };

        let mut runtime = self.runtime.lock().await;
        self.states
            .admission_queue
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?
            .reserve(
                &mut runtime,
                game_session_id,
                queue_key,
                premium,
                std::time::Instant::now(),
            )
    }
}
