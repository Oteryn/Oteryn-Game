impl FreshAdmissionStore {
    async fn apply_complete_reconnect_with(
        &self,
        custody: Option<super::runtime_scope_assignment::NodeIncarnationProof>,
        request: std::sync::Arc<CompleteReconnectRequestV1>,
        source: std::sync::Arc<dyn CompleteReconnectSourceV1 + Send + Sync>,
        capabilities: Option<CurrentCapabilityCheck>,
    ) -> Result<CompleteReconnectOutcomeV1> {
        use super::admission_journal::JournalBackend;
        let store = (*self).clone();
        let backend = store.guards.backend.clone();
        let root = match &backend {
            JournalBackend::Root(root) => Some(root),
            #[cfg(any(test, feature = "test-support"))]
            JournalBackend::Legacy(_) => None,
        };
        if request.kind() == CompleteReconnectRequestKindV1::Commit
            && matches!(
                &request.operation().recovery.credential,
                CompleteReconnectCredentialV1::Fast(_)
            )
            && let Some(root) = root
        {
            let now = tokio::time::Instant::now();
            // Task-local join state does not cross `spawn_task`; capture and fold it
            // into the SQL leaf deadline before spawning.
            let deadline = super::db::join_leaf_deadline_from(
                super::db::holder_deadline(),
                now,
            );
            let mut holder = root.try_acquire_ready()?;
            let task_root = root.clone();
            let task = root.spawn_task(async move {
                let (outcome, retire_holder) = match tokio::time::timeout_at(
                    deadline,
                    store.stage_complete_reconnect(
                        &mut holder,
                        Some(deadline),
                        custody,
                        request,
                        source,
                        capabilities,
                    ),
                )
                .await
                {
                    Ok(Ok(StagedCompleteReconnect::Write { transaction, outcome })) => {
                        if super::admission_journal::commit_pass_transaction(transaction, Some(deadline))
                            .await
                            .is_ok()
                        {
                            (Ok(outcome), false)
                        } else {
                            (Ok(CompleteReconnectOutcomeV1::Ambiguous), true)
                        }
                    }
                    Ok(Ok(StagedCompleteReconnect::Done(outcome))) => (Ok(outcome), false),
                    Ok(Ok(StagedCompleteReconnect::Rejected)) => {
                        (Ok(CompleteReconnectOutcomeV1::Rejected), false)
                    }
                    Ok(Err(DurabilityError::CommitOutcomeUnknown)) => {
                        (Ok(CompleteReconnectOutcomeV1::Ambiguous), true)
                    }
                    Ok(Err(error)) => (Err(error), false),
                    Err(_) => (Err(DurabilityError::RootPassDeadlineExceeded), true),
                };
                if retire_holder {
                    // Dropping the close future drops the connection and returns the
                    // pool permit. PostgreSQL owns the row lock until it ends the
                    // transaction, including when the client loses the COMMIT result.
                    let _ = tokio::time::timeout_at(deadline, holder.close()).await;
                    task_root.request_ready();
                    return outcome;
                }
                let release_deadline = std::time::Instant::now()
                    + deadline.saturating_duration_since(tokio::time::Instant::now());
                match holder.return_to_pool_observed_until(release_deadline).await {
                    sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle => outcome,
                    sqlx::pool::PoolConnectionReturnDisposition::RetiredClosed => {
                        task_root.request_ready();
                        outcome
                    }
                    sqlx::pool::PoolConnectionReturnDisposition::NoEvidence => {
                        Err(DurabilityError::InvalidStoredState)
                    }
                }
            });
            return await_fenced_reconnect(task, deadline).await;
        }

        let issued = backend.try_issue_root()?;
        backend
            .run_pass(issued, |holder, deadline| {
                Box::pin(async move {
                    match store
                        .stage_complete_reconnect(
                            holder,
                            deadline,
                            custody,
                            request,
                            source,
                            capabilities,
                        )
                        .await?
                    {
                        StagedCompleteReconnect::Done(outcome) => Ok(outcome),
                        StagedCompleteReconnect::Rejected => {
                            Ok(CompleteReconnectOutcomeV1::Rejected)
                        }
                        StagedCompleteReconnect::Write { transaction, outcome } => {
                            let result = super::admission_journal::commit_pass_transaction(
                                transaction,
                                deadline,
                            )
                            .await;
                            Ok(if result.is_ok() {
                                outcome
                            } else {
                                CompleteReconnectOutcomeV1::Ambiguous
                            })
                        }
                    }
                })
            })
            .await
    }

    async fn stage_complete_reconnect<'a>(
        &self,
        holder: &'a mut sqlx::pool::PoolConnection<sqlx::Postgres>,
        deadline: Option<tokio::time::Instant>,
        custody: Option<super::runtime_scope_assignment::NodeIncarnationProof>,
        request: std::sync::Arc<CompleteReconnectRequestV1>,
        source: std::sync::Arc<dyn CompleteReconnectSourceV1 + Send + Sync>,
        capabilities: Option<CurrentCapabilityCheck>,
    ) -> Result<StagedCompleteReconnect<'a>> {
        let store = self;
        use sqlx::Row;
        let commit = match request.kind() {
            CompleteReconnectRequestKindV1::Prepare => false,
            CompleteReconnectRequestKindV1::Commit => true,
            CompleteReconnectRequestKindV1::Reconcile => return Err(DurabilityError::Unavailable),
        };
        let operation = request.operation();
        let encoded = encode_complete_reconnect(operation)?;
        let recovery = &operation.recovery;
        let original = &recovery.original;
        let identity = &recovery.identity;
        let session_id = identity.game_session_id();
        let epoch = original.loss.observation.loss_epoch;
        let key = complete_reconnect_key(
            if commit { COMPLETE_COMMIT_KEY } else { COMPLETE_PREPARE_KEY },
            identity,
            epoch.get(),
        );
        let mut tx = super::admission_journal::begin_pass_transaction(holder, deadline).await?;
        super::db::lock_admission_relations(&mut tx).await?;
        if let Some(row) = sqlx::query("SELECT CASE WHEN octet_length(to_jsonb(r)::text) <= 131072 THEN operation_json END AS operation_json, decided_at FROM game_durability_admission_lifecycle_receipts r WHERE operation_key = $1 FOR SHARE")
            .bind(&key).fetch_optional(&mut *tx).await? {
            let stored: Option<String> = row.try_get("operation_json")?;
            if stored.as_deref() != Some(encoded.as_str()) { return Err(DurabilityError::InvalidStoredState); }
            let decided_at: i64 = row.try_get("decided_at")?;
            if decided_at < recovery.prepared_at { return Err(DurabilityError::InvalidStoredState); }
            super::admission_journal::commit_pass_transaction(tx, deadline).await?;
            return Ok(StagedCompleteReconnect::Done(reconnect_pass_outcome(commit, decided_at)));
        }
        // The exact durable original loss this recovery resumes.
        let mut loss_key = b"owning-loss-v1".to_vec();
        loss_key.extend_from_slice(session_id.as_bytes());
        loss_key.extend_from_slice(&epoch.get().to_be_bytes());
        let loss_row = sqlx::query("SELECT CASE WHEN octet_length(to_jsonb(r)::text) <= 131072 THEN operation_json END AS operation_json, decided_at FROM game_durability_admission_lifecycle_receipts r WHERE operation_key = $1 FOR SHARE")
            .bind(&loss_key).fetch_optional(&mut *tx).await?;
        let Some(loss_row) = loss_row else { return Ok(StagedCompleteReconnect::Rejected) };
        let stored_loss: Option<String> = loss_row.try_get("operation_json")?;
        let loss_decided_at: i64 = loss_row.try_get("decided_at")?;
        if stored_loss.as_deref() != Some(encode_fresh_loss(&original.loss)?.as_str())
            || loss_decided_at != original.loss_decided_at
        {
            return Ok(StagedCompleteReconnect::Rejected);
        }
        let fresh = store.session_fresh_operation_locked(&mut tx, session_id).await?
            .ok_or(DurabilityError::InvalidStoredState)?;
        if fresh.authorization.account_id != identity.account_id() {
            return Ok(StagedCompleteReconnect::Rejected);
        }
        // Current session, claim ownership, runtime owner and retained budget.
        let current = store.current_session_locked(&mut tx, session_id).await?;
        // PREPARE leaves the snapshot unchanged, so both phases bind the original.
        if current != original.session {
            return Ok(StagedCompleteReconnect::Rejected);
        }
        let mut claims = Vec::with_capacity(2);
        for expected in &original.claims {
            claims.push(store.guards.load_locked(&mut tx, &expected.key).await?);
        }
        // Recovery grants control: the locked rows must be exactly the claims the sealed
        // request validated (security allowed and generation floor, eligibility,
        // presence and holder), not merely still owned by this session.
        if claims.len() != original.claims.len()
            || claims.iter().zip(&original.claims).any(|(row, expected)| row.as_ref() != Some(expected))
            || validate_claim_ownership_v1(identity.account_id(), original.session, current, &original.claims, &claims).is_err()
        {
            return Ok(StagedCompleteReconnect::Rejected);
        }
        let runtime = store.recovery_runtime_locked(&mut tx, current).await?;
        // Channel recovery retains its exact ready owner. A named House was
        // independently proved above under current node/assignment/ACL locks;
        // its origin publication supplies only the existing compatibility policy.
        let revisions = &original.recovery;
        if !matches!(runtime.as_ref().map(|row| &row.state),
            Some(AdmissionAuthorityGuardStateV1::Runtime {
                ownership_generation, ready: true, ruleset_revision, content_revision, map_revision, world_policy_revision, ..
            })
            if *ownership_generation > 0
                && *ruleset_revision == revisions.ruleset_revision
                && *content_revision == revisions.content_revision
                && *map_revision == revisions.map_revision
                && *world_policy_revision == revisions.world_policy_revision)
        {
            return Ok(StagedCompleteReconnect::Rejected);
        }
        let Some(AdmissionAuthorityPublicationChangeV1 {
            key: AdmissionAuthorityGuardKeyV1::Runtime(policy_scope),
            state: AdmissionAuthorityGuardStateV1::Runtime { ownership_generation: policy_generation, .. }, ..
        }) = runtime.as_ref() else { return Ok(StagedCompleteReconnect::Rejected); };
        if let Some(proof) = &store.recovered_command {
            let Some(node) = custody.as_ref() else {
                return Ok(StagedCompleteReconnect::Rejected);
            };
            if Self::read_reconnect_command_locked(&mut tx, node, current, proof.key)
                .await?
                .as_ref()
                != Some(proof.as_ref())
            {
                return Ok(StagedCompleteReconnect::Rejected);
            }
        }
        let budget = store.recovery_budget_locked(&mut tx, session_id, epoch).await?;
        let expected_budget = if commit {
            // The prepared attempt is part of the durable budget by now.
            recovery_budget_after_prepare(recovery)?
        } else {
            original.budget.clone()
        };
        if budget != expected_budget {
            return Ok(StagedCompleteReconnect::Rejected);
        }
        let candidate = original.candidate;
        let attempt = identity.reconnect_attempt_ref().to_be_bytes();
        let transport = candidate.transport_ref().to_bytes();
        let decided_at: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut *tx).await?;
        let mut fast_digests = None;
        let decision = match (&custody, &recovery.credential) {
            (Some(custody), CompleteReconnectCredentialV1::Fast(binding)) => {
                fast_digests = store.validate_fast_reconnect_locked(&mut tx, custody, recovery, binding, decided_at).await?;
                if fast_digests.is_none() {
                    return Ok(StagedCompleteReconnect::Rejected);
                }
                request.validate_locked(source.as_ref(), decided_at)
            }
            (Some(custody), CompleteReconnectCredentialV1::Recovery(credential)) => {
                let Some(audit) = &credential.v2 else {
                    return Ok(StagedCompleteReconnect::Rejected);
                };
                let subject = super::recovery_evidence_composition::RecoveryEvidenceSubject::new(
                    identity.account_id(),
                    audit.signing.key_id.clone(),
                )?;
                super::recovery_evidence_composition::decide_with_registered_recovery(
                    &mut tx,
                    custody,
                    &subject,
                    |registered| {
                        request.validate_locked(
                            &RegisteredRecoverySource { inner: source.as_ref(), registered },
                            decided_at,
                        )
                    },
                )
                .await?
            }
            (None, CompleteReconnectCredentialV1::Recovery(_)) => request.validate_locked(source.as_ref(), decided_at),
            (None, CompleteReconnectCredentialV1::Fast(_)) => return Ok(StagedCompleteReconnect::Rejected),
        };
        let Ok(effect) = decision else {
            return Ok(StagedCompleteReconnect::Rejected);
        };
        // ADMIT0: PREPARE and COMMIT both require the independently locked current
        // runtime binding before any reservation, nonce consumption or session switch.
        // Exact historical receipts above retain their original outcome; replaying one
        // is not a fresh authority grant. Only the test/test-support seam may omit the check.
        match (&custody, &capabilities) {
            (_, Some(check)) if custody.is_some() || cfg!(any(test, feature = "test-support")) => {
                if !store.check_current_runtime_capabilities(&mut tx,
                    *policy_scope, *policy_generation, check).await? {
                    return Ok(StagedCompleteReconnect::Rejected);
                }
            }
            (None, None) if cfg!(any(test, feature = "test-support")) => {}
            _ => return Ok(StagedCompleteReconnect::Rejected),
        }
        if store.security_revocation_freshness_required
            && !super::platform_streams::revocation_fresh_in_transaction(&mut tx).await? {
            return Ok(StagedCompleteReconnect::Rejected);
        }
        if commit {
            if !store.complete_prepare_exists(&mut tx, identity, epoch, &encoded).await? {
                return Ok(StagedCompleteReconnect::Rejected);
            }
            if let Some(credential) = recovery.credential.recovery() {
                let consumed = sqlx::query("INSERT INTO game_durability_recovery_grant_consumptions (recovery_grant_nonce, game_session_id, reconnect_attempt_ref) VALUES ($1, encode($2,'hex')::uuid, $3) ON CONFLICT (recovery_grant_nonce) DO NOTHING")
                .bind(credential.grant_nonce.as_slice()).bind(session_id.as_bytes().as_slice()).bind(attempt.as_slice())
                .execute(&mut *tx).await?;
                if consumed.rows_affected() != 1 {
                    return Ok(StagedCompleteReconnect::Rejected);
                }
            }
            if let CompleteReconnectCredentialV1::Fast(binding) = &recovery.credential {
                let fingerprint = binding.compatibility.proof_trust_evidence().source_revision();
                // Rotation updates the same row. The shared lock survives loss
                // of the COMMIT response for as long as the transaction exists.
                if !source.fast_reconnect_signer_is_current(binding)
                    || !reconnect_proof_store::lock_active_signing_key(&mut tx, fingerprint).await?
                {
                    return Ok(StagedCompleteReconnect::Done(
                        CompleteReconnectOutcomeV1::SigningKeyInactive,
                    ));
                }
            }
            let next = effect.session();
            let switched = sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state = 2, current_generation = $2::text::numeric(20,0), current_transport_ref = $3, prepared_attempt_ref = NULL, reconnect_proof_hash=$6, reconnect_proof_expires_at=$7, reconnect_proof_channel_id=encode($8,'hex')::uuid, reconnect_proof_generation=CASE WHEN $6::bytea IS NOT NULL THEN $2::text::numeric(20,0) END WHERE game_session_id = encode($1,'hex')::uuid AND session_state = 1 AND current_transport_ref IS NULL AND prepared_attempt_ref = $4 AND current_generation = $5::text::numeric(20,0) AND ($9::bigint IS NULL OR floor(extract(epoch FROM clock_timestamp()))::bigint <= $9)")
                .bind(session_id.as_bytes().as_slice())
                .bind(next.current_connection_generation().get().to_string())
                .bind(transport.as_slice())
                .bind(attempt.as_slice())
                .bind(original.session.current_connection_generation().get().to_string())
                .bind(fast_digests.as_ref().map(|proof| proof.successor_hash.as_slice()))
                .bind(fast_digests.as_ref().map(|proof| proof.successor_expires_at))
                .bind(fast_digests.as_ref().map(|proof| proof.channel.as_bytes().as_slice()))
                .bind(fast_digests.as_ref().map(|_| candidate.prepared_deadline()))
                .execute(&mut *tx).await?;
            if switched.rows_affected() != 1 {
                if fast_digests.is_some() {
                    return Ok(StagedCompleteReconnect::Rejected);
                }
                return Err(DurabilityError::InvalidStoredState);
            }
            if store.current_session_locked(&mut tx, session_id).await? != next {
                return Err(DurabilityError::InvalidStoredState);
            }
        } else {
            // A grant nonce that was already consumed can never commit; do not let it
            // strand the session with a prepared attempt.
            if let Some(credential) = recovery.credential.recovery() {
                let spent: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_durability_recovery_grant_consumptions WHERE recovery_grant_nonce = $1)")
                .bind(credential.grant_nonce.as_slice()).fetch_one(&mut *tx).await?;
                if spent {
                    return Ok(StagedCompleteReconnect::Rejected);
                }
            }
            let reserved = sqlx::query("INSERT INTO game_durability_transport_ref_reservations (transport_ref, game_session_id, reconnect_attempt_ref, reservation_owner) VALUES ($1, encode($2,'hex')::uuid, $3, 1) ON CONFLICT (transport_ref) DO NOTHING")
                .bind(transport.as_slice()).bind(session_id.as_bytes().as_slice()).bind(attempt.as_slice())
                .execute(&mut *tx).await?;
            if reserved.rows_affected() != 1 {
                return Ok(StagedCompleteReconnect::Rejected);
            }
            let named = sqlx::query("UPDATE game_durability_reconnect_sessions SET prepared_attempt_ref = $2, attempt_count = attempt_count + 1 WHERE game_session_id = encode($1,'hex')::uuid AND session_state = 1 AND current_transport_ref IS NULL AND prepared_attempt_ref IS NULL AND attempt_count < 8")
                .bind(session_id.as_bytes().as_slice()).bind(attempt.as_slice())
                .execute(&mut *tx).await?;
            if named.rows_affected() != 1 {
                return Ok(StagedCompleteReconnect::Rejected);
            }
        }
        sqlx::query("INSERT INTO game_durability_admission_lifecycle_receipts (operation_key, operation_json, decided_at) VALUES ($1,$2,$3)")
            .bind(&key).bind(&encoded).bind(decided_at).execute(&mut *tx).await?;
        if commit {
            if store.recovery_budget_locked(&mut tx, session_id, epoch).await? != *effect.budget() {
                return Err(DurabilityError::InvalidStoredState);
            }
            recovery_locator::stage(&mut tx, session_id, true).await?;
        }
        Ok(StagedCompleteReconnect::Write {
            transaction: tx,
            outcome: reconnect_pass_outcome(commit, decided_at),
        })
    }
}

enum StagedCompleteReconnect<'a> {
    Rejected,
    Done(CompleteReconnectOutcomeV1),
    Write {
        transaction: sqlx::Transaction<'a, sqlx::Postgres>,
        outcome: CompleteReconnectOutcomeV1,
    },
}

fn reconnect_pass_outcome(commit: bool, decided_at: i64) -> CompleteReconnectOutcomeV1 {
    if commit {
        CompleteReconnectOutcomeV1::Committed { decided_at }
    } else {
        CompleteReconnectOutcomeV1::Prepared { decided_at }
    }
}

async fn await_fenced_reconnect(
    task: tokio::task::JoinHandle<Result<CompleteReconnectOutcomeV1>>,
    deadline: tokio::time::Instant,
) -> Result<CompleteReconnectOutcomeV1> {
    // Socket cancellation detaches the bounded task. PostgreSQL independently
    // holds the signing-key row lock through the transaction's outcome.
    match tokio::time::timeout_at(deadline, super::db::await_root_task(task)).await {
        Ok(outcome) => outcome,
        Err(_) => Ok(CompleteReconnectOutcomeV1::Ambiguous),
    }
}

#[cfg(test)]
mod fenced_reconnect_tests {
    use super::*;
    use std::sync::Arc;
    use tokio::sync::{RwLock, oneshot};
    use tokio::time::Instant;

    #[test]
    fn rotation_waits_for_commit_after_ambiguous_reconnect_reply()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let catalog = Arc::new(RwLock::new(()));
                let (started, committing) = oneshot::channel();
                let (resolve, resolution) = oneshot::channel();
                let (acknowledge, acknowledgement) = oneshot::channel();

                // Model a backend that owns the row lock and is still committing
                // after the client connection and its response receiver are gone.
                let backend_catalog = catalog.clone();
                let backend = tokio::spawn(async move {
                    let fence = backend_catalog.read().await;
                    let _ = started.send(());
                    let _ = resolution.await;
                    drop(fence);
                    assert!(acknowledge.send(()).is_err());
                });

                let (client_finished, wait_for_client) = oneshot::channel();
                let task = tokio::spawn(async move {
                    let _ = tokio::time::timeout_at(Instant::now(), acknowledgement).await;
                    let _ = client_finished.send(());
                    Ok(CompleteReconnectOutcomeV1::Ambiguous)
                });
                committing.await?;
                assert_eq!(
                    await_fenced_reconnect(task, Instant::now()).await?,
                    CompleteReconnectOutcomeV1::Ambiguous,
                );
                wait_for_client.await?;
                assert!(catalog.try_write().is_err());
                resolve
                    .send(())
                    .map_err(|_| "backend stopped waiting for COMMIT")?;
                backend.await?;
                assert!(catalog.try_write().is_ok());
                Ok(())
            })
    }
}
