use super::*;

#[derive(Clone)]
pub struct ReconnectProofOwnerV1 {
    pub session: GameSessionId,
    pub account: String,
    pub character: crate::foundation::CharacterId,
    pub world: crate::foundation::WorldId,
    pub channel: crate::foundation::ChannelId,
    pub generation: crate::foundation::ConnectionGeneration,
}

#[derive(Clone, Copy)]
pub struct ReconnectProofDigestV1 {
    pub digest: [u8; 32],
    pub expires_at: i64,
}

pub(super) async fn lock_active_signing_key(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fingerprint: &str,
) -> Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT public.game_lock_reconnect_signing_key($1)")
            .bind(fingerprint)
            .fetch_one(&mut **tx)
            .await?,
    )
}

impl FreshAdmissionStore {
    /// Observe the exact active controller under the admission fence before
    /// sending an acceptance without a proof or replaying an acceptance.
    pub async fn reconnect_controller_current(
        &self,
        session: GameSessionId,
        world: crate::foundation::WorldId,
        channel: crate::foundation::ChannelId,
        generation: u64,
        transport: AuthenticatedTransportRefV1,
    ) -> Result<bool> {
        let backend = self.guards.backend.clone();
        let issued = backend.try_issue_root()?;
        backend.run_pass(issued, move |holder, deadline| Box::pin(async move {
            let mut tx =
                super::super::admission_journal::begin_pass_transaction(holder, deadline).await?;
            super::super::db::lock_admission_relations(&mut tx).await?;
            let current = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1 FROM game_durability_reconnect_sessions s
                    WHERE s.game_session_id=encode($1,'hex')::uuid AND s.session_state=2
                      AND s.world_id=encode($2,'hex')::uuid
                      AND (s.runtime_scope_kind<>1 OR s.runtime_scope_channel_id=encode($3,'hex')::uuid)
                      AND s.current_generation=$4::text::numeric AND s.current_transport_ref=$5
                      AND NOT game_security_session_revoked(s.game_session_id)
                      AND NOT EXISTS (
                          SELECT 1 FROM game_staff_disconnects d WHERE d.game_session_id=s.game_session_id
                      )
                )",
            )
            .bind(session.as_bytes().as_slice())
            .bind(world.as_bytes().as_slice())
            .bind(channel.as_bytes().as_slice())
            .bind(generation.to_string())
            .bind(transport.to_bytes().as_slice())
            .fetch_one(&mut *tx).await?;
            super::super::admission_journal::commit_pass_read(tx, deadline).await?;
            Ok(current)
        })).await
    }

    /// Match a signature-verified bearer against its durable current binding before
    /// disclosing state-specific diagnostics. Terminal rows retain their proof.
    #[allow(
        clippy::too_many_arguments,
        reason = "the exact proof binding and caller deadline"
    )]
    pub async fn match_reconnect_proof(
        &self,
        session: GameSessionId,
        character: CharacterId,
        route: (WorldId, ChannelId),
        generation: ConnectionGeneration,
        proof: ReconnectProofDigestV1,
        signing_fingerprint: &str,
        budget: tokio::time::Instant,
    ) -> Result<Option<(GameSessionState, Option<i64>, i64)>> {
        let signing_fingerprint = signing_fingerprint.to_owned();
        let backend = self.guards.backend.clone();
        let issued = match &backend {
            super::super::admission_journal::JournalBackend::Root(root) => {
                Some(root.try_issue_semantic_pass_by(budget)?)
            }
            #[cfg(any(test, feature = "test-support"))]
            super::super::admission_journal::JournalBackend::Legacy(_) => None,
        };
        backend.run_pass(issued, move |holder, deadline| Box::pin(async move {
            let mut tx = super::super::admission_journal::begin_pass_transaction(holder, deadline).await?;
            if !lock_active_signing_key(&mut tx, &signing_fingerprint).await? {
                return Ok(None);
            }
            let row: Option<(i16, Option<i64>, i64)> = sqlx::query_as(
                "SELECT session_state, original_grace_deadline,
                        floor(extract(epoch FROM statement_timestamp()))::bigint
                 FROM game_durability_reconnect_sessions
                 WHERE game_session_id=encode($1,'hex')::uuid
                   AND character_id=encode($2,'hex')::uuid AND world_id=encode($3,'hex')::uuid
                   AND reconnect_proof_channel_id=encode($4,'hex')::uuid
                   AND (runtime_scope_kind<>1 OR runtime_scope_channel_id=encode($4,'hex')::uuid)
                   AND current_generation=$5::text::numeric AND reconnect_proof_generation=current_generation
                   AND reconnect_proof_hash=$6 AND reconnect_proof_expires_at=$7
                   AND reconnect_proof_expires_at>floor(extract(epoch FROM statement_timestamp()))::bigint",
            )
            .bind(session.as_bytes().as_slice())
            .bind(character.as_bytes().as_slice())
            .bind(route.0.as_bytes().as_slice())
            .bind(route.1.as_bytes().as_slice())
            .bind(generation.get().to_string())
            .bind(proof.digest.as_slice())
            .bind(proof.expires_at)
            .fetch_optional(&mut *tx).await?;
            super::super::admission_journal::commit_pass_read(tx, deadline).await?;
            row.map(|(state, grace, now)| {
                let state = match state {
                    1 => GameSessionState::Reconnectable,
                    2 => GameSessionState::Active,
                    3 => GameSessionState::Terminal,
                    _ => return Err(DurabilityError::InvalidStoredState),
                };
                Ok((state, grace, now))
            }).transpose()
        })).await
    }

    /// Publish one proof for the exact controller accepted by the authoritative owner.
    /// A duplicate call never overwrites an already-published generation.
    pub async fn issue_reconnect_proof(
        &self,
        owner: ReconnectProofOwnerV1,
        transport: AuthenticatedTransportRefV1,
        proof: ReconnectProofDigestV1,
        signing_fingerprint: &str,
    ) -> Result<bool> {
        let signing_fingerprint = signing_fingerprint.to_owned();
        let backend = self.guards.backend.clone();
        let issued = backend.try_issue_root()?;
        backend
            .run_pass(issued, move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::admission_journal::begin_pass_transaction(holder, deadline)
                            .await?;
                    super::super::db::lock_admission_relations(&mut tx).await?;
                    let updated = sqlx::query(
                        "UPDATE game_durability_reconnect_sessions
                         SET reconnect_proof_hash=$1, reconnect_proof_expires_at=$2,
                             reconnect_proof_channel_id=encode($3,'hex')::uuid,
                             reconnect_proof_generation=current_generation
                         WHERE game_session_id=encode($4,'hex')::uuid
                           AND account_id=$5::text::uuid
                           AND character_id=encode($6,'hex')::uuid
                           AND world_id=encode($7,'hex')::uuid AND session_state=2
                           AND current_transport_ref=$8 AND current_generation=$9::text::numeric
                           AND (runtime_scope_kind<>1 OR runtime_scope_channel_id=encode($3,'hex')::uuid)
                           AND (reconnect_proof_generation IS DISTINCT FROM current_generation
                                OR (reconnect_proof_hash=$1 AND reconnect_proof_expires_at=$2))
                           AND $2>floor(extract(epoch FROM clock_timestamp()))::bigint",
                    )
                    .bind(proof.digest.as_slice())
                    .bind(proof.expires_at)
                    .bind(owner.channel.as_bytes().as_slice())
                    .bind(owner.session.as_bytes().as_slice())
                    .bind(&owner.account)
                    .bind(owner.character.as_bytes().as_slice())
                    .bind(owner.world.as_bytes().as_slice())
                    .bind(transport.to_bytes().as_slice())
                    .bind(owner.generation.get().to_string())
                    .execute(&mut *tx)
                    .await?;
                    if updated.rows_affected() != 1
                        || !lock_active_signing_key(&mut tx, &signing_fingerprint).await?
                    {
                        return Ok(false);
                    }
                    super::super::admission_journal::commit_pass_transaction(tx, deadline).await?;
                    Ok(true)
                })
            })
            .await
    }
}

use super::super::runtime_scope_assignment::NodeIncarnationProof;
use crate::foundation::fnd04_verifier::RecoveryAccountSecurityObservationV2;
use crate::foundation::{AuthorityEvidenceFenceV1, CompleteFastReconnectDigestsV1};

pub struct FastReconnectAuthorityV1 {
    pub security_generation: u64,
    pub minimum_generation: u64,
    pub account_security: AuthorityEvidenceFenceV1,
    pub decided_at: i64,
    pub accepted_deadline: i64,
}

pub enum FastReconnectRefusalV1 {
    ProofExpired,
    ProofNoLongerCurrent,
    SecurityDenied,
    SecurityUnavailable,
}

impl FreshAdmissionStore {
    pub async fn observe_reconnect_proof(
        &self,
        custody: &NodeIncarnationProof,
        owner: ReconnectProofOwnerV1,
        proof: ReconnectProofDigestV1,
    ) -> Result<std::result::Result<(FastReconnectAuthorityV1, i64), FastReconnectRefusalV1>> {
        let backend = self.guards.backend.clone();
        let issued = backend.try_issue_root()?;
        let custody = custody.clone();
        backend
            .run_pass(issued, move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::admission_journal::begin_pass_transaction(holder, deadline)
                            .await?;
                    super::super::db::lock_admission_relations(&mut tx).await?;
                    let now_ms: i64 = sqlx::query_scalar(
                        "SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint",
                    )
                    .fetch_one(&mut *tx)
                    .await?;
                    let result =
                        observe_locked(&mut tx, &custody, &owner, proof, now_ms.div_euclid(1000))
                            .await?;
                    super::super::admission_journal::commit_pass_read(tx, deadline).await?;
                    Ok(result.map(|authority| (authority, now_ms)))
                })
            })
            .await
    }

    pub(super) async fn validate_fast_reconnect_locked(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        custody: &NodeIncarnationProof,
        recovery: &CompleteReconnectOperationV1,
        binding: &crate::foundation::CompleteFastReconnectBindingV1,
        now: i64,
    ) -> Result<Option<CompleteFastReconnectDigestsV1>> {
        let Some(digests) = binding.durable_digests.as_ref() else {
            return Ok(None);
        };
        let identity = &recovery.identity;
        if binding.proof_generation != binding.predecessor.get()
            || binding.replacement_proof_generation
                != recovery.original.candidate.connection_generation().get()
            || digests.successor_hash == digests.predecessor_hash
            || digests.successor_expires_at <= now
        {
            return Ok(None);
        }
        let owner = ReconnectProofOwnerV1 {
            session: identity.game_session_id(),
            account: identity.account_id().to_owned(),
            character: identity.character_id(),
            world: identity.world_id(),
            channel: digests.channel,
            generation: binding.predecessor,
        };
        let proof = ReconnectProofDigestV1 {
            digest: digests.predecessor_hash,
            expires_at: digests.predecessor_expires_at,
        };
        Ok(observe_locked(tx, custody, &owner, proof, now)
            .await?
            .ok()
            .filter(|evidence| {
                evidence.security_generation == binding.compatibility.account_security_generation()
                    && &evidence.account_security
                        == binding.compatibility.platform_security_evidence()
                    && recovery.original.candidate.prepared_deadline() <= evidence.accepted_deadline
            })
            .map(|_| digests.clone()))
    }
}

async fn observe_locked(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    custody: &NodeIncarnationProof,
    owner: &ReconnectProofOwnerV1,
    proof: ReconnectProofDigestV1,
    now: i64,
) -> Result<std::result::Result<FastReconnectAuthorityV1, FastReconnectRefusalV1>> {
    if proof.expires_at <= now {
        return Ok(Err(FastReconnectRefusalV1::ProofExpired));
    }
    let generation: Option<String> = sqlx::query_scalar(
        "SELECT admission_security_generation::text FROM game_durability_reconnect_sessions s
         WHERE game_session_id=encode($1,'hex')::uuid AND account_id=$2::text::uuid
           AND character_id=encode($3,'hex')::uuid AND world_id=encode($4,'hex')::uuid
           AND reconnect_proof_channel_id=encode($5,'hex')::uuid
           AND (runtime_scope_kind<>1 OR runtime_scope_channel_id=encode($5,'hex')::uuid)
           AND current_generation=$6::text::numeric AND reconnect_proof_generation=current_generation
           AND reconnect_proof_hash=$7 AND reconnect_proof_expires_at=$8
           AND session_state=1 AND current_transport_ref IS NULL
           AND NOT game_security_session_revoked(s.game_session_id)
           AND NOT EXISTS (
                SELECT 1 FROM game_staff_disconnects d WHERE d.game_session_id=s.game_session_id
           )
         FOR UPDATE",
    )
    .bind(owner.session.as_bytes().as_slice())
    .bind(&owner.account)
    .bind(owner.character.as_bytes().as_slice())
    .bind(owner.world.as_bytes().as_slice())
    .bind(owner.channel.as_bytes().as_slice())
    .bind(owner.generation.get().to_string())
    .bind(proof.digest.as_slice())
    .bind(proof.expires_at)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(generation) = generation else {
        return Ok(Err(FastReconnectRefusalV1::ProofNoLongerCurrent));
    };
    let security_generation: u64 = generation
        .parse()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let security = super::super::recovery_evidence_composition::fast_reconnect_security_locked(
        tx,
        custody,
        &owner.account,
    )
    .await?;
    if !security.allowed || security.minimum_generation > security_generation {
        return Ok(Err(FastReconnectRefusalV1::SecurityDenied));
    }
    Ok(
        account_evidence(security, security_generation, now, proof.expires_at)
            .ok_or(FastReconnectRefusalV1::SecurityUnavailable),
    )
}

fn account_evidence(
    security: RecoveryAccountSecurityObservationV2,
    security_generation: u64,
    now: i64,
    expires_at: i64,
) -> Option<FastReconnectAuthorityV1> {
    let provenance = security.provenance;
    if now < provenance.source_observed_at {
        return None;
    }
    let uncertainty = i64::try_from(provenance.clock_uncertainty_seconds).ok()?;
    let accepted_deadline = provenance
        .source_observed_at
        .checked_add(5)?
        .checked_sub(uncertainty)?
        .min(expires_at.checked_sub(1)?);
    if now > accepted_deadline {
        return None;
    }
    let account_security = AuthorityEvidenceFenceV1::new(
        &provenance.source_authority,
        "platform_security",
        "existing_actor_recovery",
        &provenance.source_revision.to_string(),
        &provenance.decision_identity,
        provenance.source_observed_at,
    )
    .ok()?;
    Some(FastReconnectAuthorityV1 {
        security_generation,
        minimum_generation: security.minimum_generation,
        account_security,
        decided_at: now,
        accepted_deadline,
    })
}
