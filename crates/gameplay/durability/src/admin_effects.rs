//! Game-owned authority checks for ADM durable owners.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, types::Json};

#[derive(Debug)]
pub enum AuthorityError {
    Forbidden,
    Expired,
    Database(sqlx::Error),
}

/// Checks the authenticated intent against all resolved targets and records the
/// decision in the caller's effect transaction. Keep the transaction open until
/// the effect and durable receipt have committed together.
pub async fn authorize_effect(
    tx: &mut PgConnection,
    request: &Value,
    targets: &[Value],
) -> Result<(), AuthorityError> {
    check(tx, request, targets, true).await
}

/// ADM-01 executors preserve their existing policy until the deployment
/// provisions its first Game authority snapshot.
pub async fn authorize_legacy_effect(
    tx: &mut PgConnection,
    request: &Value,
    targets: &[Value],
) -> Result<(), AuthorityError> {
    check(tx, request, targets, false).await
}

async fn check(
    tx: &mut PgConnection,
    request: &Value,
    targets: &[Value],
    required: bool,
) -> Result<(), AuthorityError> {
    let decision: String = sqlx::query_scalar("SELECT game_admin_authorize_effect($1,$2,$3)")
        .bind(Json(request))
        .bind(Json(targets))
        .bind(required)
        .fetch_one(tx)
        .await
        .map_err(AuthorityError::Database)?;
    match decision.as_str() {
        "authorized" => Ok(()),
        "disabled" if !required => Ok(()),
        "expired" => Err(AuthorityError::Expired),
        _ => Err(AuthorityError::Forbidden),
    }
}

/// A deadline raised by the deferred database constraint proves rollback.
pub fn authority_deadline_elapsed(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|db| db.code().as_deref() == Some("AD001"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempt {
    Legacy,
    Registered,
    Recorded,
    ConflictRecorded,
}

#[derive(Debug)]
pub enum AttemptError {
    Conflict,
    Superseded,
    Database(sqlx::Error),
}

/// Reserve the exact signed delivery under its immutable command and current
/// route owner. Call in the same transaction as the durable delivery journal.
pub async fn register_effect_attempt(
    tx: &mut PgConnection,
    request: &Value,
    intent_digest: &str,
    agent: &str,
    owner_epoch: i64,
) -> Result<Attempt, AttemptError> {
    let status: String =
        sqlx::query_scalar("SELECT game_admin_register_effect_attempt($1,$2,$3,$4)")
            .bind(Json(request))
            .bind(intent_digest)
            .bind(agent)
            .bind(owner_epoch)
            .fetch_one(tx)
            .await
            .map_err(AttemptError::Database)?;
    attempt_status(&status)
}

/// Fence the attempt at the durable owner. Recorded deliveries are read-only.
pub async fn lock_effect_attempt(
    tx: &mut PgConnection,
    request: &Value,
    agent: &str,
) -> Result<Attempt, AttemptError> {
    let status: String = sqlx::query_scalar("SELECT game_admin_lock_effect_attempt($1,$2)")
        .bind(Json(request))
        .bind(agent)
        .fetch_one(tx)
        .await
        .map_err(AttemptError::Database)?;
    attempt_status(&status)
}

/// Persist the original receipt in the same transaction as the effect.
pub async fn record_effect_attempt(
    tx: &mut PgConnection,
    request: &Value,
    agent: &str,
    receipt: &Value,
) -> Result<(), AttemptError> {
    let status: String = sqlx::query_scalar("SELECT game_admin_record_effect_attempt($1,$2,$3)")
        .bind(Json(request))
        .bind(agent)
        .bind(Json(receipt))
        .fetch_one(tx)
        .await
        .map_err(AttemptError::Database)?;
    match attempt_status(&status)? {
        Attempt::Legacy | Attempt::Registered => Ok(()),
        Attempt::Recorded | Attempt::ConflictRecorded => Err(AttemptError::Conflict),
    }
}

fn attempt_status(status: &str) -> Result<Attempt, AttemptError> {
    match status {
        "disabled" => Ok(Attempt::Legacy),
        "registered" => Ok(Attempt::Registered),
        "recorded" => Ok(Attempt::Recorded),
        "conflict_recorded" => Ok(Attempt::ConflictRecorded),
        "superseded" => Err(AttemptError::Superseded),
        _ => Err(AttemptError::Conflict),
    }
}

/// Save the exact typed artifact while the preview authorization and attempt
/// are still in the caller's transaction.
pub async fn store_effect_preview(
    tx: &mut PgConnection,
    request: &Value,
    digest: &str,
    preview: &Value,
) -> Result<(), AuthorityError> {
    if !matches_digest(preview, digest).map_err(AuthorityError::Database)? {
        return Err(AuthorityError::Forbidden);
    }
    let saved: bool = sqlx::query_scalar("SELECT game_admin_store_effect_preview($1,$2,$3)")
        .bind(Json(request))
        .bind(digest)
        .bind(Json(preview))
        .fetch_one(tx)
        .await
        .map_err(AuthorityError::Database)?;
    if saved {
        Ok(())
    } else {
        Err(AuthorityError::Forbidden)
    }
}

/// The authenticated control caller supplies the expected command, original
/// delivery and current route owner. Missing evidence remains unresolved.
pub struct EffectLedgerRead<'a> {
    pub issuer: &'a str,
    pub operation_id: &'a str,
    pub intent_digest: &'a str,
    pub previous_request_id: &'a str,
    pub agent_id: &'a str,
    pub owner_epoch: i64,
}

/// Obtain an authoritative cut. A closure reason can seal a pending attempt;
/// an effect committed before the cut is returned unchanged.
pub async fn read_effect_ledger(
    tx: &mut PgConnection,
    read: &EffectLedgerRead<'_>,
    close_reason: Option<&str>,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_admin_reconcile_effect_ledger($1,$2::uuid,$3,$4::uuid,$5,$6,$7)",
    )
    .bind(read.issuer)
    .bind(read.operation_id)
    .bind(read.intent_digest)
    .bind(read.previous_request_id)
    .bind(read.agent_id)
    .bind(read.owner_epoch)
    .bind(close_reason)
    .fetch_one(tx)
    .await
}

/// Admit the signed immutable plan in the authorized parent command's effect
/// transaction. The parent receipt must commit before stages can start.
pub async fn admit_effect_job(
    tx: &mut PgConnection,
    signed_request: &Value,
    agent: &str,
    plan: &Value,
    plan_digest: &str,
) -> Result<bool, sqlx::Error> {
    if !matches_digest(plan, plan_digest)? {
        return Ok(false);
    }
    sqlx::query_scalar("SELECT game_admin_admit_effect_job($1,$2,$3,$4)")
        .bind(Json(signed_request))
        .bind(agent)
        .bind(Json(plan))
        .bind(plan_digest)
        .fetch_one(tx)
        .await
}

pub struct EffectStageExecution<'a> {
    pub stage_id: &'a str,
    pub authorization_revision: i64,
    pub agent_id: &'a str,
    pub owner_epoch: i64,
    pub operation: &'a str,
    pub observed_revision_digest: &'a str,
}

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectStageDecision {
    Authorized { stage: Value },
    Committed { receipt: Value },
    Refused { receipt: Value },
}

/// Recheck Game service and originating staff authority while the owner holds
/// the actual domain target locks. A refusal is itself a durable stage outcome.
pub async fn begin_effect_stage(
    tx: &mut PgConnection,
    execution: &EffectStageExecution<'_>,
) -> Result<Option<EffectStageDecision>, sqlx::Error> {
    let decision: Option<Json<EffectStageDecision>> =
        sqlx::query_scalar("SELECT game_admin_begin_effect_stage($1::uuid,$2,$3,$4,$5,$6)")
            .bind(execution.stage_id)
            .bind(execution.authorization_revision)
            .bind(execution.agent_id)
            .bind(execution.owner_epoch)
            .bind(execution.operation)
            .bind(execution.observed_revision_digest)
            .fetch_one(tx)
            .await?;
    Ok(decision.map(|Json(value)| value))
}

/// Finish only an authorized stage in the same effect transaction. A deferred
/// database guard rejects a commit missing its receipt or past its deadline.
pub async fn commit_effect_stage(
    tx: &mut PgConnection,
    execution: &EffectStageExecution<'_>,
    result: &Value,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar("SELECT game_admin_commit_effect_stage($1::uuid,$2,$3)")
        .bind(execution.stage_id)
        .bind(execution.authorization_revision)
        .bind(Json(result))
        .fetch_one(tx)
        .await
}

/// Read the authorized stage cut with a Game control credential. A close can
/// seal an expired or superseded stage before a new decision is issued.
pub async fn read_effect_stage(
    tx: &mut PgConnection,
    execution: &EffectStageExecution<'_>,
    plan_digest: &str,
    close: bool,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar("SELECT game_admin_read_effect_stage($1::uuid,$2,$3,$4,$5,$6)")
        .bind(execution.stage_id)
        .bind(execution.authorization_revision)
        .bind(plan_digest)
        .bind(execution.agent_id)
        .bind(execution.owner_epoch)
        .bind(close)
        .fetch_one(tx)
        .await
}

fn matches_digest(body: &Value, digest: &str) -> Result<bool, sqlx::Error> {
    let canonical =
        serde_jcs::strict::to_vec(body).map_err(|error| sqlx::Error::Encode(Box::new(error)))?;
    Ok(URL_SAFE_NO_PAD.encode(Sha256::digest(canonical)) == digest)
}
