use oteryn_admin_contracts::{
    EffectLedgerEvidence, EffectLedgerReceipt, ErrorCode as E, Preview, Request, Response,
    ResultSchemaRevision, SignedEffectLedger, Status, Target, digest, signed_bytes,
};
use oteryn_gameplay_durability::admin_effects::{
    Attempt, AttemptError, AuthorityError, EffectLedgerRead, authority_deadline_elapsed,
    authorize_legacy_effect, lock_effect_attempt, read_effect_ledger, record_effect_attempt,
};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use std::{future::Future, time::Duration};
use tokio::time::Instant;

mod adm_g18_migrations;
mod reconcile;
mod sanctions;
mod staff;
pub use adm_g18_migrations::MigrationRoute;
pub use reconcile::PendingResult;
#[cfg(test)]
pub(crate) use sanctions::finish_sanction_projection;

pub(crate) const DATABASE_REPLY_BUDGET: Duration = Duration::from_secs(5);
pub(crate) const JOURNAL_LATE_GRACE_SECONDS: i64 = 24 * 60 * 60;

pub trait NonceStore {
    /// Atomic claim, including expired-row replacement. False is a replay.
    fn claim_nonce(
        &mut self,
        nonce: &str,
        now: i64,
    ) -> impl Future<Output = Result<bool, E>> + Send;
}
pub struct CommandCommit<'a> {
    pub request: &'a Request,
    pub replay_digest: &'a str,
    pub response: &'a Response,
    pub worlds: &'a [String],
    pub world_inventory: &'a [String],
    pub nodes: &'a [String],
    pub signing_key: &'a ed25519_dalek::SigningKey,
    pub now: i64,
    pub deadline: tokio::time::Instant,
}
/// Whether finalization failed before COMMIT or lost proof of the outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishError {
    /// The disconnect fence committed and the native terminal receipt is pending.
    CharacterDisconnectPending,
    /// Finalization stopped before submitting COMMIT.
    Rejected(E),
    /// This delivery was journaled, and its executor proved it did not issue an effect.
    NotIssued(E),
    /// COMMIT was attempted by the store and the durable outcome needs confirmation.
    CommitUnknown,
    /// The node could have issued the command and has no confirmed reply.
    IssuedUnknown,
    /// The node could not read the durable outcome.
    ReadFailed,
}

impl From<E> for FinishError {
    fn from(error: E) -> Self {
        Self::Rejected(error)
    }
}

pub enum StoredEffect {
    /// A journaled legacy delivery carries the binding for its exact envelope.
    Legacy(Option<String>),
    NoAttempt,
    Unknown,
    Evidence(Box<EffectLedgerEvidence>),
}

/// A committed disconnect projection carries no effect receipt or ledger ID.
pub struct DisconnectPreviewEvidence {
    pub preview: Preview,
    pub completed_at: String,
}

pub enum DeliverySave {
    /// The exact envelope owns the slot and this is its retained body.
    Exact(serde_json::Value),
    Absent,
    /// The slot belongs to another envelope or owner epoch.
    Occupied,
    /// The exact delivery has already been closed.
    Closed,
    /// The exact envelope has an attempt that cannot publish yet.
    Pending,
}

pub trait IdempotencyStore {
    fn reconcile_local_effect(
        &self,
        _request: &Request,
        _agent: &str,
        _owner_epoch: u64,
        _close: Option<E>,
    ) -> impl Future<Output = Result<StoredEffect, E>> + Send {
        std::future::ready(Ok(StoredEffect::Legacy(None)))
    }

    /// A store without transactional alert ownership cannot acknowledge an alert.
    fn finish_ack(
        &mut self,
        _commit: CommandCommit<'_>,
    ) -> impl Future<Output = Result<Response, FinishError>> + Send {
        std::future::ready(Err(E::AdmTargetUnavailable.into()))
    }

    fn finish_g18_migrations(
        &mut self,
        _route: &MigrationRoute,
        _commit: CommandCommit<'_>,
    ) -> impl Future<Output = Result<Response, FinishError>> + Send {
        std::future::ready(Err(E::AdmTargetUnavailable.into()))
    }
    fn finish_sanction(
        &mut self,
        _commit: CommandCommit<'_>,
    ) -> impl Future<Output = Result<Response, FinishError>> + Send {
        std::future::ready(Err(E::AdmTargetUnavailable.into()))
    }

    fn incident_pool(&self) -> Option<&PgPool> {
        None
    }

    /// Records a heartbeat that Platform accepted, for `admin.agent.list`.
    fn record_presence(
        &self,
        _config: &crate::config::Config,
        _catalog_digest: &str,
    ) -> impl Future<Output = Result<(), E>> + Send {
        std::future::ready(Ok(()))
    }

    /// Returns true when the exact command envelope was journaled at authority revision zero.
    fn journal(
        &mut self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        binding: &str,
    ) -> impl Future<Output = Result<bool, E>> + Send;
    fn due(
        &mut self,
        agent: &str,
        epoch: i64,
        now: i64,
    ) -> impl Future<Output = Result<Option<PendingResult>, E>> + Send;
    fn can_publish_attempt(
        &self,
        _request: &Request,
        _agent: &str,
        _owner_epoch: u64,
    ) -> impl Future<Output = Result<bool, E>> + Send {
        std::future::ready(Ok(true))
    }

    /// Returns the durable body when the exact delivery row was updated.
    fn save_delivery(
        &mut self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        body: &serde_json::Value,
    ) -> impl Future<Output = Result<DeliverySave, E>> + Send;
    /// Recheck the exact, open journal binding after a failed save.
    fn bound_delivery_body(
        &self,
        _agent: &str,
        _owner_epoch: u64,
        _request: &Request,
        _body: &serde_json::Value,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, E>> + Send {
        std::future::ready(Ok(None))
    }

    /// Close an acknowledged delivery or retire a definitively refused delivery.
    fn close_delivery(
        &mut self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
    ) -> impl Future<Output = Result<(), E>> + Send;
    fn node_receipt(
        &mut self,
        request: &Request,
        binding: &str,
    ) -> impl Future<Output = Result<Option<oteryn_admin_contracts::NodeReceipt>, E>> + Send;

    /// Recover a projection for the exact journaled disconnect delivery.
    fn disconnect_preview(
        &self,
        _agent: &str,
        _owner_epoch: u64,
        _request: &Request,
        _binding: &str,
    ) -> impl Future<Output = Result<Option<DisconnectPreviewEvidence>, E>> + Send {
        std::future::ready(Ok(None))
    }

    /// Audit refusals that happen outside a command transaction.
    fn audit(
        &mut self,
        request: &Request,
        digest: &str,
        response: &Response,
        now: i64,
    ) -> impl Future<Output = Result<(), E>> + Send;
    fn lookup(
        &mut self,
        operation_id: &str,
    ) -> impl Future<Output = Result<Option<(String, Response)>, E>> + Send;
    /// Check the shared operation claim and return any retained agent result.
    fn lookup_claim(
        &mut self,
        operation_id: &str,
        binding: &str,
        node_command: bool,
    ) -> impl Future<Output = Result<Option<Response>, E>> + Send;
    fn trusted_effect_preview(
        &self,
        _request: &Request,
    ) -> impl Future<Output = Result<Option<String>, E>> + Send {
        std::future::ready(Ok(None))
    }
    /// Fetch the original signed wire body for outbound delivery.
    fn retained_wire(
        &self,
        _response: &Response,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, E>> + Send {
        std::future::ready(Ok(None))
    }
    /// Atomically retains the result and ledger; concurrent callers receive the winner.
    fn finish(
        &mut self,
        request: &Request,
        replay_digest: &str,
        response: &Response,
        now: i64,
        deadline: Instant,
    ) -> impl Future<Output = Result<Response, FinishError>> + Send;
}
#[derive(Clone)]
pub struct PostgresStore {
    pub pool: PgPool,
}
impl NonceStore for PostgresStore {
    async fn claim_nonce(&mut self, nonce: &str, now: i64) -> Result<bool, E> {
        let row = sqlx::query("INSERT INTO admin_request_nonces(nonce,expires_at) VALUES($1,to_timestamp($2::double precision)+interval '24 hours') ON CONFLICT(nonce) DO UPDATE SET expires_at=EXCLUDED.expires_at WHERE admin_request_nonces.expires_at<=to_timestamp($2::double precision) RETURNING nonce")
            .bind(nonce).bind(now as f64).fetch_optional(&self.pool).await.map_err(|_| E::AdmTargetUnavailable)?;
        Ok(row.is_some())
    }
}
impl IdempotencyStore for PostgresStore {
    async fn record_presence(
        &self,
        config: &crate::config::Config,
        catalog_digest: &str,
    ) -> Result<(), E> {
        // A superseded epoch never replaces its successor's row.
        sqlx::query(
            "INSERT INTO admin_agent_presence AS p
                 (agent_id,owner_epoch,build_revision,catalog_digest,worlds,last_heartbeat)
             VALUES ($1,$2,$3,$4,$5,clock_timestamp())
             ON CONFLICT (agent_id) DO UPDATE SET owner_epoch=EXCLUDED.owner_epoch,
                 build_revision=EXCLUDED.build_revision,catalog_digest=EXCLUDED.catalog_digest,
                 worlds=EXCLUDED.worlds,last_heartbeat=EXCLUDED.last_heartbeat
             WHERE p.owner_epoch<=EXCLUDED.owner_epoch",
        )
        .bind(&config.agent_id)
        .bind(i64::try_from(config.owner_epoch).map_err(|_| E::AdmInternal)?)
        .bind(&config.build_revision)
        .bind(catalog_digest)
        .bind(&config.worlds)
        .execute(&self.pool)
        .await
        .map_err(|_| E::AdmTargetUnavailable)?;
        Ok(())
    }

    async fn reconcile_local_effect(
        &self,
        request: &Request,
        agent: &str,
        owner_epoch: u64,
        not_issued: Option<E>,
    ) -> Result<StoredEffect, E> {
        let mut tx = self.pool.begin().await.map_err(ack_error)?;
        let outcome = resolve_attempt(&mut tx, request, agent, owner_epoch, not_issued).await?;
        if matches!(&outcome, StoredEffect::Evidence(proof)
            if matches!(proof.receipt, Some(EffectLedgerReceipt::NoEffect(_))))
        {
            tx.commit().await.map_err(ack_error)?;
        }
        Ok(outcome)
    }

    async fn finish_ack(&mut self, commit: CommandCommit<'_>) -> Result<Response, FinishError> {
        finish_prepared(commit.deadline, self.prepare_ack(&commit)).await
    }

    async fn finish_g18_migrations(
        &mut self,
        route: &MigrationRoute,
        commit: CommandCommit<'_>,
    ) -> Result<Response, FinishError> {
        let result =
            finish_prepared(commit.deadline, self.prepare_g18_migrations(route, &commit)).await;
        match result {
            Err(FinishError::NotIssued(E::AdmTargetUnavailable)) => Err(FinishError::ReadFailed),
            result => result,
        }
    }

    async fn finish_sanction(
        &mut self,
        commit: CommandCommit<'_>,
    ) -> Result<Response, FinishError> {
        if oteryn_admin_contracts::Operation::parse(&commit.request.operation)
            .is_some_and(oteryn_admin_contracts::Operation::is_staff_write)
        {
            return finish_prepared(commit.deadline, self.prepare_staff(&commit)).await;
        }
        finish_prepared(commit.deadline, self.prepare_sanction(&commit)).await
    }

    fn incident_pool(&self) -> Option<&PgPool> {
        Some(&self.pool)
    }

    async fn journal(
        &mut self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        binding: &str,
    ) -> Result<bool, E> {
        Self::journal(self, agent, owner_epoch, request, binding).await
    }

    async fn can_publish_attempt(
        &self,
        request: &Request,
        agent: &str,
        owner_epoch: u64,
    ) -> Result<bool, E> {
        sqlx::query_scalar("SELECT game_admin_can_publish_attempt($1,$2,$3)")
            .bind(sqlx::types::Json(request))
            .bind(agent)
            .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
            .fetch_one(&self.pool)
            .await
            .map_err(ack_error)
    }

    async fn due(&mut self, agent: &str, epoch: i64, now: i64) -> Result<Option<PendingResult>, E> {
        Self::due(self, agent, epoch, now).await
    }

    async fn save_delivery(
        &mut self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        body: &serde_json::Value,
    ) -> Result<DeliverySave, E> {
        Self::save_delivery(self, agent, owner_epoch, request, body).await
    }

    async fn close_delivery(
        &mut self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
    ) -> Result<(), E> {
        Self::close_delivery(self, agent, owner_epoch, request).await
    }

    async fn bound_delivery_body(
        &self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        body: &serde_json::Value,
    ) -> Result<Option<serde_json::Value>, E> {
        sqlx::query_scalar(
            "SELECT COALESCE(body,$4) FROM admin_result_delivery
             WHERE agent_id=$1 AND request_id=$2::uuid AND request=$3 AND owner_epoch=$5
               AND retry_at <> 'infinity'",
        )
        .bind(agent)
        .bind(&request.request_id)
        .bind(sqlx::types::Json(request))
        .bind(body)
        .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)
    }

    async fn node_receipt(
        &mut self,
        request: &Request,
        binding: &str,
    ) -> Result<Option<oteryn_admin_contracts::NodeReceipt>, E> {
        Self::node_receipt(self, request, binding).await
    }

    async fn disconnect_preview(
        &self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        binding: &str,
    ) -> Result<Option<DisconnectPreviewEvidence>, E> {
        Self::disconnect_preview(self, agent, owner_epoch, request, binding).await
    }

    async fn audit(
        &mut self,
        request: &Request,
        digest: &str,
        response: &Response,
        now: i64,
    ) -> Result<(), E> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| E::AdmTargetUnavailable)?;
        append_ledger(
            &mut connection,
            request,
            &request.target,
            digest,
            response,
            now,
            &[],
        )
        .await
    }
    async fn lookup(&mut self, operation_id: &str) -> Result<Option<(String, Response)>, E> {
        let row = sqlx::query(
            "SELECT params_digest,result FROM admin_idempotency WHERE admin_operation_id=$1::uuid",
        )
        .bind(operation_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| E::AdmTargetUnavailable)?;
        row.map(|r| {
            let digest = r.try_get("params_digest").map_err(|_| E::AdmInternal)?;
            let result: serde_json::Value = r.try_get("result").map_err(|_| E::AdmInternal)?;
            Ok((digest, retained_response(result)?))
        })
        .transpose()
    }
    async fn lookup_claim(
        &mut self,
        operation_id: &str,
        binding: &str,
        node_command: bool,
    ) -> Result<Option<Response>, E> {
        let row: Option<(String, Option<serde_json::Value>)> = sqlx::query_as(
            "SELECT COALESCE(c.binding, i.params_digest), i.result
             FROM (SELECT $1::uuid AS operation_id) requested
             LEFT JOIN admin_command_claims c USING (operation_id)
             LEFT JOIN admin_idempotency i ON i.admin_operation_id = requested.operation_id
             WHERE c.operation_id IS NOT NULL OR i.admin_operation_id IS NOT NULL",
        )
        .bind(operation_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| E::AdmTargetUnavailable)?;
        let Some((prior, result)) = row else {
            return Ok(None);
        };
        if prior != binding || node_command != result.is_none() {
            return Err(E::AdmIdempotencyConflict);
        }
        result.map(retained_response).transpose()
    }
    async fn trusted_effect_preview(&self, request: &Request) -> Result<Option<String>, E> {
        let Some(digest) = request
            .params
            .get("preview_digest")
            .and_then(serde_json::Value::as_str)
        else {
            return Ok(None);
        };
        let intent = oteryn_admin_contracts::effect_intent_digest(request)
            .map_err(|_| E::AdmInvalidParams)?;
        sqlx::query_scalar("SELECT game_admin_read_effect_preview($1,$2)")
            .bind(digest)
            .bind(intent)
            .fetch_one(&self.pool)
            .await
            .map_err(ack_error)
    }

    async fn retained_wire(&self, response: &Response) -> Result<Option<serde_json::Value>, E> {
        sqlx::query_scalar(
            "SELECT result FROM admin_idempotency
             WHERE admin_operation_id=$1::uuid AND result->>'signature'=$2",
        )
        .bind(&response.admin_operation_id)
        .bind(&response.signature)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| E::AdmTargetUnavailable)
    }

    async fn finish(
        &mut self,
        request: &Request,
        replay_digest: &str,
        response: &Response,
        now: i64,
        deadline: Instant,
    ) -> Result<Response, FinishError> {
        finish_prepared(
            deadline,
            self.prepare_read_result(request, replay_digest, response, now),
        )
        .await
    }
}

fn retained_response(body: serde_json::Value) -> Result<Response, E> {
    ResultSchemaRevision::from_envelope(&body)
        .and_then(|revision| revision.parse_retained(body))
        .map_err(|_| E::AdmInternal)
}

async fn resolve_attempt(
    connection: &mut PgConnection,
    request: &Request,
    agent: &str,
    owner_epoch: u64,
    not_issued: Option<E>,
) -> Result<StoredEffect, E> {
    let reason = not_issued
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_| E::AdmInternal)?;
    let proof: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT game_admin_resolve_local_effect($1,$2,$3,$4)")
            .bind(sqlx::types::Json(request))
            .bind(agent)
            .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
            .bind(reason.as_ref().and_then(serde_json::Value::as_str))
            .fetch_one(&mut *connection)
            .await
            .map_err(ack_error)?;
    let Some(proof) = proof else {
        return Ok(StoredEffect::Unknown);
    };
    if proof["legacy"] == true {
        return Ok(StoredEffect::Legacy(
            proof["binding"].as_str().map(str::to_owned),
        ));
    }
    if proof["no_attempt"] == true {
        return Ok(StoredEffect::NoAttempt);
    }
    let proof: Box<EffectLedgerEvidence> =
        serde_json::from_value(proof).map_err(|_| E::AdmInternal)?;
    if let Some(EffectLedgerReceipt::NoEffect(receipt)) = &proof.receipt {
        let closed = crate::policy::timestamp(&receipt.closed_at).ok_or(E::AdmInternal)?;
        insert_ledger(
            connection,
            request,
            &request.target,
            &digest(&request.params).map_err(|_| E::AdmInternal)?,
            LedgerOutcome {
                id: &receipt.ledger_id,
                status: if receipt.reason == E::AdmExpired {
                    Status::Expired
                } else {
                    Status::Rejected
                },
                error: Some(receipt.reason),
                agent,
                now: closed,
            },
            &[],
        )
        .await?;
    }
    Ok(StoredEffect::Evidence(proof))
}

async fn finish_prepared(
    deadline: Instant,
    preparation: impl Future<Output = Result<(Option<Transaction<'static, Postgres>>, Response), E>>,
) -> Result<Response, FinishError> {
    let (tx, response) = tokio::time::timeout_at(deadline, preparation)
        .await
        .map_err(|_| FinishError::NotIssued(E::AdmExpired))?
        .map_err(FinishError::NotIssued)?;
    if let Some(tx) = tx {
        crate::read::check_deadline(deadline).map_err(FinishError::NotIssued)?;
        commit_retained_result(tx.commit()).await?;
    }
    Ok(response)
}

pub(crate) async fn commit_retained_result(
    reply: impl Future<Output = Result<(), sqlx::Error>>,
) -> Result<(), FinishError> {
    // A disconnected or timed-out COMMIT can already be durable.
    match tokio::time::timeout(DATABASE_REPLY_BUDGET, reply).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) if authority_deadline_elapsed(&error) => {
            Err(FinishError::NotIssued(E::AdmExpired))
        }
        _ => Err(FinishError::CommitUnknown),
    }
}

impl PostgresStore {
    async fn prepare_read_result(
        &self,
        request: &Request,
        replay_digest: &str,
        response: &Response,
        now: i64,
    ) -> Result<(Option<Transaction<'static, Postgres>>, Response), E> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| E::AdmTargetUnavailable)?;
        let result = serde_json::to_value(response).map_err(|_| E::AdmInternal)?;
        let inserted = sqlx::query("INSERT INTO admin_idempotency(admin_operation_id,params_digest,result) VALUES($1::uuid,$2,$3) ON CONFLICT DO NOTHING RETURNING admin_operation_id")
            .bind(&request.admin_operation_id).bind(replay_digest).bind(result).fetch_optional(&mut *tx).await.map_err(|error| match ack_error(error) { E::AdmIdempotencyConflict => E::AdmIdempotencyConflict, _ => E::AdmInternal })?;
        if inserted.is_none() {
            let row = sqlx::query("SELECT params_digest,result FROM admin_idempotency WHERE admin_operation_id=$1::uuid").bind(&request.admin_operation_id).fetch_one(&mut *tx).await.map_err(|_| E::AdmInternal)?;
            let prior: String = row.try_get("params_digest").map_err(|_| E::AdmInternal)?;
            if prior != replay_digest {
                return Err(E::AdmIdempotencyConflict);
            }
            let value: serde_json::Value = row.try_get("result").map_err(|_| E::AdmInternal)?;
            return Ok((
                None,
                serde_json::from_value(value).map_err(|_| E::AdmInternal)?,
            ));
        }
        let params_digest = digest(&request.params).map_err(|_| E::AdmInternal)?;
        append_ledger(
            &mut tx,
            request,
            &request.target,
            &params_digest,
            response,
            now,
            &[],
        )
        .await?;
        Ok((Some(tx), response.clone()))
    }
    async fn prepare_ack(
        &self,
        commit: &CommandCommit<'_>,
    ) -> Result<(Option<Transaction<'static, Postgres>>, Response), E> {
        use oteryn_admin_contracts::{AlertAckParams, AlertAckResult, OperationResult, sign};
        let r = commit.request;
        let mut tx = self.pool.begin().await.map_err(ack_error)?;
        sqlx::query(
            "SELECT set_config('statement_timeout','5s',true), set_config('TimeZone','UTC',true),
                    set_config('search_path','pg_catalog,public',true)",
        )
        .execute(&mut *tx)
        .await
        .map_err(ack_error)?;
        let request_json = serde_json::to_value(r).map_err(|_| E::AdmInternal)?;
        let attempt = lock_effect_attempt(&mut tx, &request_json, &commit.response.agent_id)
            .await
            .map_err(attempt_error)?;
        // Serialize the operation before touching the alert. Identical retries can
        // replay even after scope data is retired; a changed binding never writes.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text,0))")
            .bind(format!("admin-ack:{}", r.admin_operation_id))
            .execute(&mut *tx)
            .await
            .map_err(ack_error)?;
        let prior: Option<(String, serde_json::Value)> = sqlx::query_as(
            "SELECT params_digest,result FROM admin_idempotency WHERE admin_operation_id=$1::uuid LIMIT 1",
        )
        .bind(&r.admin_operation_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ack_error)?;
        if let Some((digest, value)) = prior {
            if digest != commit.replay_digest {
                return Err(E::AdmIdempotencyConflict);
            }
            let response = serde_json::from_value(value).map_err(|_| E::AdmInternal)?;
            return Ok((None, response));
        }
        if attempt == Attempt::Recorded {
            return Err(E::AdmIdempotencyConflict);
        }
        if attempt != Attempt::Legacy && r.risk_class == oteryn_admin_contracts::RiskClass::R4 {
            // Alert acknowledgment has no operation-specific preview executor.
            return Err(E::AdmControlMissing);
        }
        if r.dry_run {
            return Err(E::AdmPreconditionFailed);
        }
        if r.target.character_id.is_some() || r.target.account_ref.is_some() {
            return Err(E::AdmInvalidParams);
        }
        let params: AlertAckParams =
            serde_json::from_value(r.params.clone()).map_err(|_| E::AdmInvalidParams)?;
        let alert = uuid::Uuid::parse_str(&params.alert_id).map_err(|_| E::AdmInvalidParams)?;
        let worlds: Vec<_> = commit
            .worlds
            .iter()
            .filter_map(|w| uuid::Uuid::parse_str(w).ok())
            .collect();
        let nodes: Vec<_> = commit
            .nodes
            .iter()
            .filter_map(|n| uuid::Uuid::parse_str(n).ok())
            .collect();
        let world = r
            .target
            .world_id
            .as_deref()
            .map(uuid::Uuid::parse_str)
            .transpose()
            .map_err(|_| E::AdmInvalidParams)?;
        let node = r
            .target
            .node_id
            .as_deref()
            .map(uuid::Uuid::parse_str)
            .transpose()
            .map_err(|_| E::AdmInvalidParams)?;
        let (effective_world, effective_node, existing): (String, Option<String>, Option<String>) = sqlx::query_as(
            r#"SELECT world_id::text, node_id::text, to_char(acknowledged_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
               FROM admin_diagnostic_alerts WHERE alert_id=$1 AND world_id=ANY($2)
                 AND (node_id IS NULL OR node_id=ANY($3)) AND ($4::uuid IS NULL OR world_id=$4)
                 AND ($5::uuid IS NULL OR node_id=$5) LIMIT 1 FOR UPDATE NOWAIT"#,
        )
        .bind(alert)
        .bind(&worlds)
        .bind(&nodes)
        .bind(world)
        .bind(node)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ack_error)?
        .ok_or(E::AdmTargetNotFound)?;
        let resolved_target = Target {
            world_id: Some(effective_world),
            node_id: effective_node,
            ..r.target.clone()
        };
        authorize_legacy_effect(
            &mut tx,
            &request_json,
            &[serde_json::to_value(&resolved_target).map_err(|_| E::AdmInternal)?],
        )
        .await
        .map_err(authority_error)?;
        let first = existing.is_none();
        let acknowledged_at = if let Some(existing) = existing {
            existing
        } else {
            sqlx::query_scalar(
                r#"UPDATE admin_diagnostic_alerts SET acknowledged_at=to_timestamp($2::double precision)
                   WHERE alert_id=$1 RETURNING
                   to_char(acknowledged_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
            )
            .bind(alert).bind(commit.now as f64).fetch_one(&mut *tx).await.map_err(ack_error)?
        };
        let effect = first.then_some(LedgerEffect::AlertAcknowledged {
            alert_id: &params.alert_id,
            acknowledged_at: &acknowledged_at,
        });
        let mut response = commit.response.clone();
        response.result = Some(OperationResult::OpsAlertsAck(AlertAckResult {
            alert_id: params.alert_id.clone(),
            acknowledged_at: acknowledged_at.clone(),
        }));
        response.signature = sign(&response, commit.signing_key).map_err(|_| E::AdmInternal)?;
        // The normal finish path also reserves with INSERT. This reservation
        // prevents a concurrent, differently bound operation from winning after
        // the preflight lookup. A lost reservation rolls the effect back.
        let inserted = sqlx::query(
            "INSERT INTO admin_idempotency(admin_operation_id,params_digest,result)
             VALUES($1::uuid,$2,$3) ON CONFLICT DO NOTHING RETURNING admin_operation_id",
        )
        .bind(&r.admin_operation_id)
        .bind(commit.replay_digest)
        .bind(serde_json::to_value(&response).map_err(|_| E::AdmInternal)?)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ack_error)?;
        if inserted.is_none() {
            return Err(E::AdmIdempotencyConflict);
        }
        let params_digest = digest(&r.params).map_err(|_| E::AdmInternal)?;
        append_ledger(
            &mut tx,
            r,
            &resolved_target,
            &params_digest,
            &response,
            commit.now,
            effect.as_slice(),
        )
        .await?;
        record_effect_attempt(
            &mut tx,
            &request_json,
            &response.agent_id,
            &serde_json::to_value(&response).map_err(|_| E::AdmInternal)?,
        )
        .await
        .map_err(attempt_error)?;
        Ok((Some(tx), response))
    }
}

#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum LedgerEffect<'a> {
    AlertAcknowledged {
        alert_id: &'a str,
        acknowledged_at: &'a str,
    },
    MigrationsApplied {
        result: &'a oteryn_admin_contracts::OperationResult,
    },
    SanctionDecision {
        result: &'a oteryn_admin_contracts::OperationResult,
    },
    StaffDecision {
        effect: &'a oteryn_gameplay_durability::durability::platform_streams::enforcement::staff::StaffEffect,
    },
}

/// Caller-owned transaction: DB effects use this same connection.
async fn append_ledger(
    tx: &mut PgConnection,
    r: &Request,
    target: &Target,
    digest: &str,
    response: &Response,
    now: i64,
    effects: &[LedgerEffect<'_>],
) -> Result<(), E> {
    let inserted = insert_ledger(
        tx,
        r,
        target,
        digest,
        LedgerOutcome {
            id: response.game_ledger_id.as_deref().ok_or(E::AdmInternal)?,
            status: response.status,
            error: response.error.as_ref().map(|error| error.code),
            agent: &response.agent_id,
            now,
        },
        effects,
    )
    .await?;
    if inserted == 0 {
        return Err(E::AdmInternal);
    }
    Ok(())
}

struct LedgerOutcome<'a> {
    id: &'a str,
    status: Status,
    error: Option<E>,
    agent: &'a str,
    now: i64,
}

async fn insert_ledger(
    tx: &mut PgConnection,
    r: &Request,
    target: &Target,
    digest: &str,
    outcome: LedgerOutcome<'_>,
    effects: &[LedgerEffect<'_>],
) -> Result<u64, E> {
    let target = serde_json::to_value(target).map_err(|_| E::AdmInternal)?;
    let risk = serde_json::to_value(r.risk_class).map_err(|_| E::AdmInternal)?;
    let status = serde_json::to_value(outcome.status).map_err(|_| E::AdmInternal)?;
    let error = outcome
        .error
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_| E::AdmInternal)?;
    // Reconciliation can inspect the same terminal receipt repeatedly. Its
    // ledger id is already fixed by the attempt lock and must be inserted once.
    let inserted = sqlx::query("INSERT INTO admin_command_ledger(ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,canonical_request,signer_key_id,admin_id,risk_class,target,status,error_code,effects,started_at,finished_at,agent_id) VALUES($1::uuid,$2::uuid,$3::uuid,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,to_timestamp($15::double precision),to_timestamp($15::double precision),$16) ON CONFLICT DO NOTHING")
        .bind(outcome.id).bind(&r.request_id).bind(&r.admin_operation_id).bind(&r.operation).bind(i32::try_from(r.operation_version).map_err(|_| E::AdmInternal)?)
        .bind(digest).bind(signed_bytes(r).map_err(|_| E::AdmInternal)?).bind(&r.signer_key_id).bind(&r.actor.admin_id).bind(risk.as_str().ok_or(E::AdmInternal)?)
        .bind(target).bind(status.as_str().ok_or(E::AdmInternal)?).bind(error.as_ref().and_then(|v| v.as_str())).bind(sqlx::types::Json(effects)).bind(outcome.now as f64).bind(outcome.agent)
        .execute(tx).await.map_err(|_| E::AdmInternal)?;
    Ok(inserted.rows_affected())
}

/// The claim keys conflict by constraint; the identity registry (4155) raises
/// the same unique-violation code itself, which carries no constraint name.
pub(crate) fn identity_conflict(db: &dyn sqlx::error::DatabaseError) -> bool {
    db.code().as_deref() == Some("23505")
        && matches!(
            db.constraint(),
            None | Some("admin_command_claims_pkey" | "admin_command_claims_request_id_key")
        )
}

fn ack_error(error: sqlx::Error) -> E {
    match error {
        sqlx::Error::Database(ref db) if identity_conflict(db.as_ref()) => {
            E::AdmIdempotencyConflict
        }
        sqlx::Error::Database(ref db)
            if matches!(db.code().as_deref(), Some("55P03" | "57014")) =>
        {
            E::AdmBusy
        }
        _ => E::AdmTargetUnavailable,
    }
}

fn authority_error(error: AuthorityError) -> E {
    match error {
        AuthorityError::Forbidden => E::AdmForbidden,
        AuthorityError::Expired => E::AdmExpired,
        AuthorityError::Database(error) => ack_error(error),
    }
}

fn attempt_error(error: AttemptError) -> E {
    match error {
        AttemptError::Conflict => E::AdmIdempotencyConflict,
        AttemptError::Superseded => E::AdmAgentSuperseded,
        AttemptError::Database(error) => ack_error(error),
    }
}

/// Reconcile an original delivery using the authenticated Game control pool.
/// Sign only a known durable reconciliation cut with the current owner's key.
pub async fn signed_effect_ledger(
    control: &PgPool,
    read: &EffectLedgerRead<'_>,
    close: Option<E>,
    signing_key: &ed25519_dalek::SigningKey,
) -> Result<Option<SignedEffectLedger>, E> {
    let reason = close
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_| E::AdmInternal)?;
    let mut tx = control.begin().await.map_err(ack_error)?;
    let proof = read_effect_ledger(
        &mut tx,
        read,
        reason.as_ref().and_then(serde_json::Value::as_str),
    )
    .await
    .map_err(ack_error)?;
    tx.commit().await.map_err(ack_error)?;
    proof
        .map(|proof| {
            let evidence = serde_json::from_value(proof).map_err(|_| E::AdmInternal)?;
            SignedEffectLedger::issue(evidence, signing_key).map_err(|_| E::AdmInternal)
        })
        .transpose()
}
