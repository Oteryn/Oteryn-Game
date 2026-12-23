//! The single prepared/fenced terminal-release writer, extracted from its owner.
use super::offline_terminal::TerminalEffect;
use super::*;

/// Test builds name which release check refused; all of them return the same error.
fn release_refused(_reason: &'static str) -> DurabilityError {
    #[cfg(any(test, feature = "test-support"))]
    eprintln!("diag terminal_release unavailable reason={_reason}");
    DurabilityError::Unavailable
}

impl FreshAdmissionStore {
    /// Revalidate a prepared terminal release against current claims at the deciding transaction.
    pub async fn release(&self, transition: &TerminalReleaseClaimTransitionV1) -> Result<i64> {
        // Boxed: the bed-aware writer's state machine is large, and reconnect/loss
        // release chains nest it under other large futures (stack overflow otherwise).
        Box::pin(self.release_with_bed(transition, None))
            .await
            .map(|(at, _)| at)
    }

    pub(in crate::durability) async fn release_with_bed(
        &self,
        transition: &TerminalReleaseClaimTransitionV1,
        bed: Option<super::super::bed_sleep::BedSleepPlan>,
    ) -> Result<(i64, Option<super::super::bed_sleep::BedSleepOutcome>)> {
        Box::pin(self.try_release_with_bed(transition, bed, false))
            .await?
            .ok_or(DurabilityError::InvalidStoredState)
    }

    async fn try_release_with_bed(
        &self,
        transition: &TerminalReleaseClaimTransitionV1,
        bed: Option<super::super::bed_sleep::BedSleepPlan>,
        require_pvp_clear: bool,
    ) -> Result<Option<(i64, Option<super::super::bed_sleep::BedSleepOutcome>)>> {
        let encoded = encode_lifecycle(transition.evidence())?;
        let transition = transition.clone();
        let store = self.clone();
        let backend = self.guards.backend.clone();
        let issued = backend.try_issue_root()?;
        backend.run_pass(issued, move |holder, deadline| Box::pin(async move {
            let evidence = transition.evidence();
            let mut tx = super::super::admission_journal::begin_pass_transaction(holder, deadline).await?;
            super::super::db::lock_admission_relations(&mut tx).await?;
            if let Some(prior) = lifecycle_replay(&mut tx, evidence, &encoded).await? {
                // Another terminal cause can share this claim transition. Only
                // the bed's own immutable receipt proves that sleep committed.
                let outcome = match bed {
                    Some(bed) => Some(bed.apply(&mut tx).await?),
                    None => None,
                };
                super::super::admission_journal::commit_pass_transaction(tx, deadline).await?;
                return Ok(Some((prior, outcome)));
            }
            let session_id = evidence.operation.current_session().current_game_session_id();
            let current = store.current_session_locked(&mut tx, session_id).await?;
            if let Some(epoch)=store.staff_loss {
                if current.session_state()!=GameSessionState::Reconnectable || current.current_transport().is_some()
                    || current.current_control_loss_epoch()!=Some(epoch)
                { return Err(release_refused("staff_loss_session_moved")); }
                let inherited:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_activity_runtime_returns a JOIN game_durability_reconnect_sessions s ON s.game_session_id=a.source_game_session_id JOIN game_durability_reconnect_sessions d ON d.game_session_id=a.destination_game_session_id WHERE a.destination_game_session_id=encode($1,'hex')::uuid AND $2::text::numeric=1 AND s.control_loss_epoch IS NOT NULL AND s.original_grace_deadline=d.original_grace_deadline AND d.control_loss_epoch=1)")
                    .bind(session_id.as_bytes().as_slice()).bind(epoch.get().to_string()).fetch_one(&mut *tx).await?;
                if !inherited && !has_owning_loss_receipt(&mut tx,session_id.as_bytes().as_slice(),epoch.get()).await? { return Err(release_refused("staff_loss_no_loss_receipt")); }
                let signed:bool=sqlx::query_scalar("SELECT game_security_session_revoked(encode($1,'hex')::uuid) OR EXISTS(SELECT 1 FROM game_staff_disconnects d WHERE d.game_session_id=encode($1,'hex')::uuid OR EXISTS(SELECT 1 FROM game_activity_runtime_returns a WHERE a.destination_game_session_id=encode($1,'hex')::uuid AND a.source_game_session_id=d.game_session_id))")
                    .bind(session_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                if !signed { return Err(release_refused("staff_disconnect_unsigned")); }
            }
            if let Some(proof) = &store.retired_holder
                && !retired_holder_release::validate(&mut tx, proof, current).await? {
                return Err(release_refused("retired_holder_proof"));
            }
            if let Some(proof) = &store.departed_activity
                && !proof.validate(&mut tx, current).await? {
                return Err(release_refused("departed_activity_proof"));
            }
            if let Some(proof) = &store.offline_activity_mismatch
                && !proof.validate(&mut tx, current).await? {
                return Err(release_refused("offline_mismatch_proof"));
            }
            let mut rows = Vec::with_capacity(2);
            for prior in &evidence.transition.predecessors { rows.push(store.guards.load_locked(&mut tx, &prior.key).await?); }
            if !store.guards.successor_history_available(&mut tx, &evidence.transition.successors, &rows).await? { return Err(release_refused("successor_history")); }
            let encoded_successors = evidence.transition.successors.iter().map(|row| encode_guard(row, store.guards.maximum_guard_bytes)).collect::<Result<Vec<_>>>()?;
            let decided_at: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint").fetch_one(&mut *tx).await?;
            let successors = transition.validate_locked(&rows, current, decided_at).map_err(|_| release_refused("transition_invalid"))?;
            if require_pvp_clear {
                // The victim's death writer uses the same admission relation
                // lock. Observe its contributor deadlines before any terminal write.
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_character_pvp_state
                     WHERE character_id=encode($1,'hex')::uuid
                       AND GREATEST(logout_block_until, kill_block_until) > clock_timestamp())",
                )
                .bind(current.current_character_lease().character_id().as_bytes().as_slice())
                .fetch_one(&mut *tx)
                .await?;
                if blocked {
                    super::super::admission_journal::commit_pass_read(tx, deadline).await?;
                    return Ok(None);
                }
            }
            let slept = if let Some(bed) = bed {
                let outcome = bed.apply(&mut tx).await?;
                if outcome != super::super::bed_sleep::BedSleepOutcome::Slept {
                    return Ok(Some((decided_at, Some(outcome))));
                }
                Some(outcome)
            } else { None };
            if let Some(training) = &store.training_logout { training.prepare(&mut tx).await?; }
            if let Some(final_position) = store.final_position {
                write_final_position(&mut tx, &current, &final_position, store.final_house.as_ref(), store.pending_vocation_refill).await?;
            }
            store.write_terminal_effect(&mut tx, current, TerminalEffect { evidence, encoded: &encoded, successors, rows: &rows, encoded_successors: &encoded_successors, decided_at }).await?;
            recovery_locator::stage(&mut tx, session_id, false).await?;
            super::super::admission_journal::commit_pass_transaction(tx, deadline).await?;
            Ok(Some((decided_at, slept)))
        })).await
    }

    pub(super) async fn release_current_claims(
        &self,
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        now: i64,
        account_id: &str,
    ) -> Result<ExpiredLossReleaseV1> {
        self.try_release_current_claims(current, now, account_id, false)
            .await?
            .ok_or(DurabilityError::InvalidStoredState)
    }

    pub(super) async fn try_release_current_claims(
        &self,
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        now: i64,
        account_id: &str,
        require_pvp_clear: bool,
    ) -> Result<Option<ExpiredLossReleaseV1>> {
        let Some(transition) =
            Box::pin(self.prepare_current_claims_release(current, now, account_id)).await?
        else {
            return Ok(Some(ExpiredLossReleaseV1::NotApplicable));
        };
        match Box::pin(self.try_release_with_bed(&transition, None, require_pvp_clear)).await {
            Ok(released) => {
                Ok(released.map(|(decided_at, _)| ExpiredLossReleaseV1::Released { decided_at }))
            }
            Err(error) if error.is_holder_unavailable() => Err(error),
            Err(error) => match self.reconcile_lifecycle(transition.evidence()).await {
                Ok(Some(decided_at)) => Ok(Some(ExpiredLossReleaseV1::Released { decided_at })),
                // A busy reconciliation cannot turn a possibly issued transaction
                // into a pre-issue checkout failure.
                Ok(None) => Err(error),
                Err(reconcile_error) if reconcile_error.is_holder_unavailable() => Err(error),
                Err(reconcile_error) => Err(reconcile_error),
            },
        }
    }
    pub(in crate::durability) async fn prepare_current_claims_release(
        &self,
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        now: i64,
        account_id: &str,
    ) -> Result<Option<TerminalReleaseClaimTransitionV1>> {
        let keys = [
            AdmissionAuthorityGuardKeyV1::Account {
                account_id: account_id.into(),
            },
            AdmissionAuthorityGuardKeyV1::Character(current.commit().character_id()),
        ];
        let predecessors = self
            .guards
            .load(&keys)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| release_refused("release_guards_missing"))?;
        Self::prepare_claims_from_rows(current, now, account_id, predecessors)
    }
}
