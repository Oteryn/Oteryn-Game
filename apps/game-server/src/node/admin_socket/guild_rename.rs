use super::{
    Effect, NodeAdminRequest, NodeResult, PgConnection, Preview, Reply, bind_effect_preview,
    read_error, refused,
};
use oteryn_admin_contracts::{ErrorCode as E, GuildRenameResult, PreviewImpact};
use sqlx::Acquire;

pub(super) async fn handle(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let request = &envelope.request;
    let envelope_json = serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?;
    let impact = if request.dry_run {
        run(tx, &envelope_json, &envelope.agent_id, true).await?
    } else {
        // The planning transaction includes the authority check. Roll it back
        // before applying so that the authoritative audit belongs to the effect.
        let mut plan = tx.begin().await.map_err(read_error)?;
        let impact = run(&mut plan, &envelope_json, &envelope.agent_id, true).await?;
        plan.rollback().await.map_err(read_error)?;
        impact
    };
    let digest =
        bind_effect_preview(tx, request, PreviewImpact::GuildRename(impact.clone())).await?;
    if request.dry_run {
        let preview = Preview {
            effects: vec![Effect {
                aggregate: "guild".into(),
                id: impact.guild_id.as_str().into(),
                before_revision: Some(impact.previous_revision.as_str().into()),
                after_revision: Some(impact.revision.as_str().into()),
            }],
            digest,
        };
        return Ok((NodeResult::GuildRename(impact), Some(preview)));
    }

    let result = run(tx, &envelope_json, &envelope.agent_id, false).await?;
    Ok((NodeResult::GuildRename(result), None))
}

async fn run(
    tx: &mut PgConnection,
    request: &serde_json::Value,
    agent: &str,
    plan_only: bool,
) -> Result<GuildRenameResult, Reply> {
    let result: sqlx::types::Json<GuildRenameResult> =
        sqlx::query_scalar("SELECT game_guild_admin_rename($1,$2,$3)")
            .bind(request)
            .bind(agent)
            .bind(plan_only)
            .fetch_one(tx)
            .await
            .map_err(translate_error)?;
    Ok(result.0)
}

fn translate_error(error: sqlx::Error) -> Reply {
    let code = error.as_database_error().and_then(|db| db.code());
    refused(match code.as_deref() {
        Some("22023") => E::AdmInvalidParams,
        Some("OG901") => E::AdmTargetNotFound,
        Some("OG902") => E::AdmExpired,
        Some("OG903") => E::AdmIdempotencyConflict,
        Some("OG904") => E::AdmPreconditionFailed,
        Some("OG905") => E::AdmPreviewStale,
        Some("OG906") => E::AdmAgentSuperseded,
        Some("OG907") => E::AdmForbidden,
        _ => return read_error(error),
    })
}
