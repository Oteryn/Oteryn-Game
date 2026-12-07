//! ADM-01 registration for the PostgreSQL migration owner.
mod credential;

use super::*;
pub use credential::MigrationRoute;
use oteryn_admin_contracts::{
    ApplyMigrationsResult, Effect, EffectPreview, EffectPreviewImpact, HostHash, Operation,
    OperationResult, Preview, sign,
};
use oteryn_gameplay_durability::{
    adm_g18_migrations::{MaintenanceWindow, MigrationBatch, MigrationBatchError, MigrationPlan},
    admin_effects::{authorize_effect, store_effect_preview},
};
use serde_json::{Value, json};
use std::fmt::Write;

impl PostgresStore {
    pub(super) async fn migration_delivery_conflict(
        &self,
        request: &Request,
        agent: &str,
        epoch: u64,
        body: &Value,
    ) -> Result<Option<Value>, E> {
        let binding = oteryn_admin_contracts::effect_command_digest(request)
            .map_err(|_| E::AdmInvalidParams)?;
        sqlx::query_scalar("SELECT game_admin_g18_migration_conflict($1,$2,$3,$4,$5)")
            .bind(sqlx::types::Json(request))
            .bind(agent)
            .bind(i64::try_from(epoch).map_err(|_| E::AdmInvalidParams)?)
            .bind(binding)
            .bind(body)
            .fetch_one(&self.pool)
            .await
            .map_err(ack_error)
    }

    pub(super) async fn prepare_g18_migrations(
        &self,
        route: &MigrationRoute,
        commit: &CommandCommit<'_>,
    ) -> Result<(Option<Transaction<'static, Postgres>>, Response), E> {
        let r = commit.request;
        let database = r.params["database_id"]
            .as_str()
            .ok_or(E::AdmInvalidParams)?;
        let window_id = r.params["maintenance_window_id"]
            .as_str()
            .ok_or(E::AdmInvalidParams)?;
        if database != route.database_id {
            return Err(E::AdmTargetNotFound);
        }
        if r.dry_run && !r.params["preview_digest"].is_null() {
            return Err(E::AdmInvalidParams);
        }

        let owner_pool = route.owner_pool(&self.pool)?;
        let mut batch = MigrationBatch::begin(&owner_pool, commit.deadline)
            .await
            .map_err(migration_error)?;
        let credential_expires = credential::verify_owner(batch.connection()).await?;
        let window = batch
            .observe_maintenance(database, window_id)
            .await
            .map_err(migration_error)?;
        if window
            .worlds()
            .iter()
            .any(|(world, _)| !commit.worlds.contains(world))
        {
            return Err(E::AdmForbidden);
        }

        let request_json = serde_json::to_value(r).map_err(|_| E::AdmInternal)?;
        let agent = commit.response.agent_id.as_str();
        match lock_effect_attempt(batch.connection(), &request_json, agent)
            .await
            .map_err(attempt_error)?
        {
            Attempt::Registered => {}
            Attempt::Recorded => return recorded_response(batch.connection(), commit).await,
            Attempt::Legacy => return Err(E::AdmForbidden),
        }
        let targets = [json!({"database_id": database, "maintenance_window_id": window_id})];
        authorize_effect(batch.connection(), &request_json, &targets)
            .await
            .map_err(authority_error)?;
        let plan = batch.plan().clone();
        let plan_digest = lower_hex(&plan.digest().map_err(|_| E::AdmInternal)?);
        let impact = impact(commit, database, window_id, &plan, &plan_digest, &window)?;
        let mut response = commit.response.clone();

        let mut transaction = if r.dry_run {
            let preview = render_preview(
                impact.digest().map_err(|_| E::AdmInternal)?,
                database,
                &plan,
            );
            let mut tx = batch.into_preview_transaction();
            store_effect_preview(
                &mut tx,
                &request_json,
                &preview.digest,
                &serde_json::to_value(impact).map_err(|_| E::AdmInternal)?,
            )
            .await
            .map_err(authority_error)?;
            response.dry_run_preview = Some(preview);
            tx
        } else {
            impact.require_match(r)?;
            let operation_id = *uuid::Uuid::parse_str(&r.admin_operation_id)
                .map_err(|_| E::AdmInvalidParams)?
                .as_bytes();
            batch
                .lock_maintenance(&window, &operation_id, &credential_expires)
                .await
                .map_err(migration_error)?;
            let tx = batch.stage(&plan).await.map_err(migration_error)?;
            response.result = Some(OperationResult::DbMigrationsApply(ApplyMigrationsResult {
                migration_plan_digest: HostHash::try_from(plan_digest)
                    .map_err(|_| E::AdmInternal)?,
                applied_count: u32::try_from(plan.pending().len())
                    .map_err(|_| E::AdmLimitExceeded)?,
            }));
            tx
        };
        response.signature = sign(&response, commit.signing_key).map_err(|_| E::AdmInternal)?;
        let receipt = serde_json::to_value(&response).map_err(|_| E::AdmInternal)?;
        let inserted = sqlx::query(
            "INSERT INTO admin_idempotency(admin_operation_id,params_digest,result)
             VALUES($1::uuid,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(&r.admin_operation_id)
        .bind(commit.replay_digest)
        .bind(&receipt)
        .execute(&mut *transaction)
        .await
        .map_err(ack_error)?;
        if inserted.rows_affected() != 1 {
            return Err(E::AdmIdempotencyConflict);
        }
        let params_digest = digest(&r.params).map_err(|_| E::AdmInternal)?;
        let effect = response
            .result
            .as_ref()
            .map(|result| LedgerEffect::MigrationsApplied { result });
        append_ledger(
            &mut transaction,
            r,
            &r.target,
            &params_digest,
            &response,
            commit.now,
            effect.as_slice(),
        )
        .await?;
        record_effect_attempt(&mut transaction, &request_json, agent, &receipt)
            .await
            .map_err(attempt_error)?;
        Ok((Some(transaction), response))
    }
}

async fn recorded_response(
    tx: &mut PgConnection,
    commit: &CommandCommit<'_>,
) -> Result<(Option<Transaction<'static, Postgres>>, Response), E> {
    let row: Option<(String, Value)> = sqlx::query_as(
        "SELECT params_digest,result FROM admin_idempotency WHERE admin_operation_id=$1::uuid",
    )
    .bind(&commit.request.admin_operation_id)
    .fetch_optional(tx)
    .await
    .map_err(ack_error)?;
    let (binding, receipt) = row.ok_or(E::AdmInternal)?;
    if binding != commit.replay_digest {
        return Err(E::AdmIdempotencyConflict);
    }
    Ok((
        None,
        serde_json::from_value(receipt).map_err(|_| E::AdmInternal)?,
    ))
}

#[derive(serde::Serialize)]
struct MigrationImpact<'a> {
    kind: &'static str,
    database_id: &'a str,
    maintenance_window_id: &'a str,
    opens_at: &'a str,
    closes_at: &'a str,
    world_revisions: &'a [(String, String)],
    assignment_fence_digest: &'a str,
    applied_head: Option<String>,
    build_revision: &'a str,
    migration_plan_digest: &'a str,
}

impl EffectPreviewImpact for MigrationImpact<'_> {
    fn operation(&self) -> &str {
        Operation::DbMigrationsApply.name()
    }
}

fn impact<'a>(
    commit: &'a CommandCommit<'_>,
    database: &'a str,
    window_id: &'a str,
    plan: &MigrationPlan,
    plan_digest: &'a str,
    window: &'a MaintenanceWindow,
) -> Result<EffectPreview<MigrationImpact<'a>>, E> {
    EffectPreview::new(
        commit.request,
        MigrationImpact {
            kind: "db_migrations_apply",
            database_id: database,
            maintenance_window_id: window_id,
            opens_at: window.opens_at(),
            closes_at: window.closes_at(),
            world_revisions: window.worlds(),
            assignment_fence_digest: window.assignment_fence_digest(),
            applied_head: plan.applied_head().map(|version| version.to_string()),
            build_revision: &commit.response.agent_build,
            migration_plan_digest: plan_digest,
        },
    )
    .map_err(|_| E::AdmInternal)
}

fn render_preview(digest: String, database: &str, plan: &MigrationPlan) -> Preview {
    let after = plan
        .pending()
        .last()
        .map(|m| m.version())
        .max(plan.applied_head());
    let mut effects = vec![Effect {
        aggregate: "database_schema".into(),
        id: database.into(),
        before_revision: plan.applied_head().map(|version| version.to_string()),
        after_revision: after.map(|version| version.to_string()),
    }];
    effects.extend(plan.pending().iter().map(|migration| Effect {
        aggregate: "database_migration".into(),
        id: migration.version().to_string(),
        before_revision: None,
        after_revision: Some(lower_hex(migration.checksum())),
    }));
    Preview { effects, digest }
}

fn lower_hex(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

fn migration_error(error: MigrationBatchError) -> E {
    match error {
        MigrationBatchError::Expired => E::AdmExpired,
        MigrationBatchError::Busy => E::AdmBusy,
        MigrationBatchError::StalePlan => E::AdmPreviewStale,
        MigrationBatchError::LedgerMismatch
        | MigrationBatchError::NonTransactional
        | MigrationBatchError::NotInMaintenance => E::AdmPreconditionFailed,
        MigrationBatchError::Database(_) => E::AdmTargetUnavailable,
    }
}
