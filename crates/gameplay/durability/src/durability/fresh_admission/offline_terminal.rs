use super::*;
use sqlx::{Postgres, Transaction};

pub(super) struct TerminalEffect<'a> {
    pub evidence: &'a AdmissionClaimLifecycleEvidenceV1,
    pub encoded: &'a str,
    pub successors: &'a [AdmissionAuthorityPublicationChangeV1],
    pub rows: &'a [Option<AdmissionAuthorityPublicationChangeV1>],
    pub encoded_successors: &'a [String],
    pub decided_at: i64,
    pub offline: bool,
}

impl FreshAdmissionStore {
    pub(super) async fn write_terminal_effect(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        effect: TerminalEffect<'_>,
    ) -> Result<()> {
        let TerminalEffect {
            evidence,
            encoded,
            successors,
            rows,
            encoded_successors,
            decided_at,
            offline,
        } = effect;
        let session_id = current.current_game_session_id();
        Box::pin(super::super::journal::capture::capture(
            tx,
            current,
            self.journal_catalogue.as_deref(),
            decided_at,
        ))
        .await?;
        let updated = sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state = 3, current_transport_ref = NULL, prepared_attempt_ref = NULL, boss_achievement_explicit_logout = $5 WHERE game_session_id = encode($1,'hex')::uuid AND current_generation = $2::text::numeric(20,0) AND character_lease_generation = $3::text::numeric(20,0) AND scope_ownership_generation = $4::text::numeric(20,0)")
    .bind(session_id.as_bytes().as_slice()).bind(current.current_connection_generation().get().to_string()).bind(current.current_character_lease().generation().to_string()).bind(current.current_scope_generation().get().to_string()).bind(self.explicit_logout).execute(&mut **tx).await?;
        if updated.rows_affected() != 1 {
            return Err(DurabilityError::Unavailable);
        }
        // M51, Crystal201189f svargrond_arena.lua:259-313: terminal cleanup
        // shares the fenced release commit; never clear a newer session.
        if offline {
            sqlx::query("SELECT game_admin_offline_release_cleanup(encode($1,'hex')::uuid)")
                .bind(session_id.as_bytes().as_slice())
                .execute(&mut **tx)
                .await?;
        } else {
            super::super::arena_match::terminal::release_terminal_pit(
                tx,
                super::super::item_transfer::CurrentCharacterItemFence {
                    character_id: crate::domain::CharacterId::from_bytes(
                        *current.current_character_lease().character_id().as_bytes(),
                    )
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                    game_session_id: session_id,
                    connection_generation: current.current_connection_generation(),
                    character_lease_generation: current.current_character_lease().generation(),
                    runtime_scope: current.current_runtime_scope(),
                    scope_ownership_generation: current.current_scope_generation(),
                },
            )
            .await?;
        }
        if let Some(node) = &self.house_release_node {
            super::super::character_last_position::release_terminal_house_entry(
                tx,
                node,
                session_id,
                current.current_character_lease().character_id(),
                decided_at,
            )
            .await?;
        }
        if self.channel_switch {
            super::super::world_party::hold_terminal_member_in_transaction(tx, session_id)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
        } else if !offline {
            super::super::world_party::remove_terminal_member_in_transaction(tx, session_id)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
        }
        sqlx::query("UPDATE game_durability_reconnect_attempts SET state = 4 WHERE game_session_id = encode($1,'hex')::uuid AND state IN (1,5)")
    .bind(session_id.as_bytes().as_slice()).execute(&mut **tx).await?;
        self.guards
            .persist_locked(tx, successors, rows, encoded_successors)
            .await?;
        sqlx::query("INSERT INTO game_durability_admission_lifecycle_receipts (operation_key, operation_json, decided_at) VALUES ($1,$2,$3)")
    .bind(lifecycle_key(evidence)).bind(encoded).bind(decided_at).execute(&mut **tx).await?;

        Ok(())
    }

    pub(super) fn prepare_claims_from_rows(
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        now: i64,
        account_id: &str,
        predecessors: Vec<AdmissionAuthorityPublicationChangeV1>,
    ) -> Result<Option<TerminalReleaseClaimTransitionV1>> {
        // Successor source times never precede a predecessor's (a row last
        // published on a faster host clock): until the durable clock catches
        // up, the fenced release refuses and a later attempt retries.
        let prepared_at = predecessors
            .iter()
            .map(|row| row.source.source_observed_at)
            .fold(now, i64::max);
        let mut successors = predecessors.clone();
        for row in &mut successors {
            row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
                expected_publication_revision: row.publication_revision,
            };
            row.publication_revision = row
                .publication_revision
                .checked_add(1)
                .ok_or(DurabilityError::InvalidStoredState)?;
            row.source.source_revision = row
                .source
                .source_revision
                .checked_add(1)
                .ok_or(DurabilityError::InvalidStoredState)?;
            row.source.decision_identity =
                format!("grace-expiry-release:{}", row.source.source_revision);
            row.source.source_observed_at = prepared_at;
            row.source.clock_uncertainty_seconds = 0;
            match &mut row.state {
                AdmissionAuthorityGuardStateV1::Account { security, presence } => {
                    security.provenance.publication_revision = row.publication_revision;
                    *presence = None;
                }
                AdmissionAuthorityGuardStateV1::Character { holder, .. } => *holder = None,
                _ => return Err(DurabilityError::InvalidStoredState),
            }
        }
        let owner = ExpiredLossReleaseOwner {
            current,
            transition: AdmissionClaimTransitionEvidenceV1 {
                predecessors,
                successors,
                prepared_at,
            },
        };
        let transition = match TerminalReleaseClaimTransitionV1::prepare(
            &owner,
            account_id,
            current,
            prepared_at,
        ) {
            Ok(transition) => transition,
            // Ownership no longer names this session: not this release's to make.
            Err(AdmissionAuthorityPublicationErrorV1::Stale) => {
                return Ok(None);
            }
            Err(_) => return Err(DurabilityError::Unavailable),
        };
        Ok(Some(transition))
    }
}

/// Exact current session identity required by the offline terminal writer.
pub struct OfflineSessionRelease {
    pub world: WorldId,
    pub character: CharacterId,
    pub session: GameSessionId,
    pub connection_generation: u64,
    pub require_kick: bool,
}

impl FreshAdmissionStore {
    /// Revalidate the world, generation and current claims in the same
    /// transaction as the ordinary terminal effect and lifecycle receipt.
    pub async fn release_offline_session(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        request: OfflineSessionRelease,
    ) -> std::result::Result<i64, super::super::offline_character::OfflineCharacterError> {
        use super::super::offline_character::{OfflineCharacterError::*, lock_offline_world};
        lock_offline_world(tx, request.world).await?;
        // An unreturned activity session must stay available to its origin
        // recovery owner, which settles the position and death-item obligations.
        let account: Option<String> = sqlx::query_scalar(
            "SELECT s.account_id::text FROM game_durability_reconnect_sessions s
             WHERE s.game_session_id=encode($1,'hex')::uuid AND s.character_id=encode($2,'hex')::uuid
               AND s.world_id=encode($3,'hex')::uuid AND s.runtime_scope_world_id=s.world_id
               AND s.current_generation=$4::text::numeric AND s.session_state IN (1,2)
               AND (NOT $5 OR s.security_revoked)
               AND (s.activity_handoff_id IS NULL OR EXISTS (
                   SELECT 1 FROM game_activity_runtime_returns r
                   WHERE r.handoff_id=s.activity_handoff_id AND r.character_id=s.character_id
                     AND r.source_game_session_id=s.game_session_id))
             FOR UPDATE OF s",
        )
        .bind(request.session.as_bytes().as_slice())
        .bind(request.character.as_bytes().as_slice())
        .bind(request.world.as_bytes().as_slice())
        .bind(request.connection_generation.to_string())
        .bind(request.require_kick)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| Read(error.into()))?;
        let account = account.ok_or(StaleTarget)?;
        let current = self
            .current_session_locked(tx, request.session)
            .await
            .map_err(Read)?;
        let keys = [
            AdmissionAuthorityGuardKeyV1::Account {
                account_id: account.clone(),
            },
            AdmissionAuthorityGuardKeyV1::Character(request.character),
        ];
        let mut rows = Vec::with_capacity(keys.len());
        for key in &keys {
            rows.push(self.guards.load_locked(tx, key).await.map_err(Read)?);
        }
        let predecessors = rows
            .iter()
            .cloned()
            .collect::<Option<Vec<_>>>()
            .ok_or(StaleTarget)?;
        let decided_at: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut **tx)
                .await
                .map_err(|error| Read(error.into()))?;
        let transition =
            Self::prepare_claims_from_rows(current, decided_at, &account, predecessors)
                .map_err(Read)?
                .ok_or(StaleTarget)?;
        let evidence = transition.evidence();
        let encoded = encode_lifecycle(evidence).map_err(Read)?;
        let successors = transition
            .validate_locked(&rows, current, decided_at)
            .map_err(|_| StaleTarget)?;
        let encoded_successors = successors
            .iter()
            .map(|row| encode_guard(row, self.guards.maximum_guard_bytes))
            .collect::<Result<Vec<_>>>()
            .map_err(Read)?;
        self.write_terminal_effect(
            tx,
            current,
            TerminalEffect {
                evidence,
                encoded: &encoded,
                successors,
                rows: &rows,
                encoded_successors: &encoded_successors,
                decided_at,
                offline: true,
            },
        )
        .await
        .map_err(Write)?;
        Ok(decided_at)
    }
}
