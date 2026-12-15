use super::{
    Effect, NodeAdminRequest, NodeResult, PgConnection, Preview, Reply, bind_effect_preview,
    guild_moderation::translate_error, read_error, refused,
};
use oteryn_admin_contracts::{
    ErrorCode as E, GuildDisbandImpact, GuildDisbandParams, GuildDisbandResult, PreviewImpact,
};
use oteryn_gameplay_durability::admin_effects::admit_effect_job;
use sqlx::types::Json;

pub(super) async fn handle(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
    params: &GuildDisbandParams,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let request = &envelope.request;
    let world = request
        .target
        .world_id
        .as_deref()
        .ok_or_else(|| refused(E::AdmInvalidParams))?;
    let request_json = serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?;
    let Json(impact): Json<GuildDisbandImpact> =
        sqlx::query_scalar("SELECT game_guild_admin_disband_inspect($1,$2)")
            .bind(&request_json)
            .bind(&envelope.agent_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(translate_error)?;
    let plan = params
        .plan(world, &impact)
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
    let result = NodeResult::GuildDisband(GuildDisbandResult {
        guild_id: impact.guild_id.clone(),
        job_id,
        pending_revision: impact.pending_revision.clone(),
        stages: u8::try_from(plan.stages.len()).map_err(|_| refused(E::AdmLimitExceeded))?,
    });
    let effect = Effect {
        aggregate: "guild".into(),
        id: impact.guild_id.as_str().into(),
        before_revision: Some(impact.previous_revision.as_str().into()),
        after_revision: Some(impact.pending_revision.as_str().into()),
    };
    let digest =
        bind_effect_preview(tx, request, PreviewImpact::GuildDisband { plan: impact }).await?;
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
    sqlx::query("SELECT game_guild_admin_disband_start($1,$2)")
        .bind(&request_json)
        .bind(&envelope.agent_id)
        .execute(tx)
        .await
        .map_err(translate_error)?;
    Ok((result, None))
}
