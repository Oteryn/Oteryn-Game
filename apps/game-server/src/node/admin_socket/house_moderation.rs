use super::{
    Effect, NodeAdminRequest, NodeResult, Operation, PgConnection, Preview, Reply,
    bind_effect_preview, read_error, refused,
};
use oteryn_admin_contracts::{
    ErrorCode as E, HouseModerationImpact, HouseModerationParams, HouseModerationResult,
    PreviewImpact,
};
use oteryn_gameplay_durability::admin_effects::admit_effect_job;
use sqlx::types::Json;

pub(super) async fn handle(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
    params: HouseModerationParams,
    operation: Operation,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let request = &envelope.request;
    let request_json = serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?;
    let Json(impact): Json<HouseModerationImpact> =
        sqlx::query_scalar("SELECT game_house_admin_inspect($1,$2)")
            .bind(&request_json)
            .bind(&envelope.agent_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(translate_error)?;
    let plan = params
        .plan(&impact)
        .map_err(|_| refused(E::AdmInvalidParams))?;
    if request.dry_run == (request.admin_operation_id == plan.job_id) {
        return Err(refused(E::AdmInvalidParams));
    }
    let job_id = plan
        .job_id
        .clone()
        .try_into()
        .map_err(|_| refused(E::AdmInternal))?;
    let plan_digest = plan.digest().map_err(|_| refused(E::AdmInvalidParams))?;
    if plan_digest != params.plan_digest {
        return Err(refused(E::AdmPreviewStale));
    }
    let effect = Effect {
        aggregate: "house".into(),
        id: impact.house_key.clone(),
        before_revision: Some(impact.revision.as_str().into()),
        after_revision: None,
    };
    let result = HouseModerationResult {
        house_key: impact.house_key.clone(),
        job_id,
        ownership_generation: impact.ownership_generation.clone(),
    };
    let (result, impact) = match operation {
        Operation::HouseEvict => (
            NodeResult::HouseEvict(result),
            PreviewImpact::HouseEvict { plan: impact },
        ),
        Operation::HouseReset => (
            NodeResult::HouseReset(result),
            PreviewImpact::HouseReset { plan: impact },
        ),
        Operation::HouseTransfer => (
            NodeResult::HouseTransfer(result),
            PreviewImpact::HouseTransfer { plan: impact },
        ),
        _ => return Err(refused(E::AdmInvalidParams)),
    };
    let digest = bind_effect_preview(tx, request, impact).await?;
    if request.dry_run {
        return Ok((
            result,
            Some(Preview {
                effects: vec![effect],
                digest,
            }),
        ));
    }
    let plan_json = serde_json::to_value(plan).map_err(|_| refused(E::AdmInternal))?;
    if !admit_effect_job(
        tx,
        &request_json,
        &envelope.agent_id,
        &plan_json,
        &plan_digest,
    )
    .await
    .map_err(read_error)?
    {
        return Err(refused(E::AdmPreconditionFailed));
    }
    sqlx::query("SELECT game_house_admin_start($1,$2)")
        .bind(&request_json)
        .bind(&envelope.agent_id)
        .execute(tx)
        .await
        .map_err(translate_error)?;
    Ok((result, None))
}

fn translate_error(error: sqlx::Error) -> Reply {
    let code = error.as_database_error().and_then(|db| db.code());
    refused(match code.as_deref() {
        Some("22007" | "22008" | "22023" | "22P02") => E::AdmInvalidParams,
        Some("OH901") => E::AdmTargetNotFound,
        Some("OH902") => E::AdmExpired,
        Some("OH903") => E::AdmIdempotencyConflict,
        Some("OH904") => E::AdmPreconditionFailed,
        Some("OH905") => E::AdmPreviewStale,
        Some("OH906") => E::AdmAgentSuperseded,
        Some("OH907") => E::AdmForbidden,
        Some("54000") => E::AdmLimitExceeded,
        _ => return read_error(error),
    })
}
