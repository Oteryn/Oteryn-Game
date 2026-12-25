use super::{
    Effect, NodeAdminRequest, NodeResult, PgConnection, Preview, Reply, bind_effect_preview,
    read_error, refused,
};
use oteryn_admin_contracts::{
    ErrorCode as E, GuildMemberRemoveResult, GuildRenameResult, PreviewImpact,
};
use sqlx::Acquire;

pub(super) async fn remove_member(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let removed = handle::<GuildMemberRemoveResult>(
        &mut *tx,
        envelope,
        "SELECT game_guild_admin_remove_member($1,$2,$3)",
        PreviewImpact::GuildMemberRemove,
        NodeResult::GuildMemberRemove,
        |impact| {
            guild_revision(
                &impact.guild_id,
                &impact.previous_revision,
                &impact.revision,
            )
        },
    )
    .await?;
    // A dry run removes nobody. The removal tells the member's running session in its own
    // transaction that the guild it knows is no longer current.
    if !envelope.request.dry_run
        && let NodeResult::GuildMemberRemove(impact) = &removed.0
    {
        sqlx::query("SELECT game_raise_character_external_revision($1::text::uuid)")
            .bind(impact.character_id.as_str())
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
    }
    Ok(removed)
}

pub(super) async fn rename(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    handle::<GuildRenameResult>(
        tx,
        envelope,
        "SELECT game_guild_admin_rename($1,$2,$3)",
        PreviewImpact::GuildRename,
        NodeResult::GuildRename,
        |impact| {
            guild_revision(
                &impact.guild_id,
                &impact.previous_revision,
                &impact.revision,
            )
        },
    )
    .await
}

fn guild_revision(
    guild_id: &oteryn_admin_contracts::EnforcementId,
    previous: &oteryn_admin_contracts::SessionGeneration,
    next: &oteryn_admin_contracts::SessionGeneration,
) -> Effect {
    Effect {
        aggregate: "guild".into(),
        id: guild_id.as_str().into(),
        before_revision: Some(previous.as_str().into()),
        after_revision: Some(next.as_str().into()),
    }
}

async fn handle<T: Clone + serde::de::DeserializeOwned + Send + Unpin + 'static>(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
    owner_query: &'static str,
    preview_impact: fn(T) -> PreviewImpact,
    node_result: fn(T) -> NodeResult,
    preview_effect: fn(&T) -> Effect,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let request = &envelope.request;
    let envelope_json = serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?;
    let impact: T = if request.dry_run {
        run(tx, owner_query, &envelope_json, &envelope.agent_id, true).await?
    } else {
        // The planning transaction includes the authority check. Roll it back
        // before applying so that the authoritative audit belongs to the effect.
        let mut plan = tx.begin().await.map_err(read_error)?;
        let impact = run(
            &mut plan,
            owner_query,
            &envelope_json,
            &envelope.agent_id,
            true,
        )
        .await?;
        plan.rollback().await.map_err(read_error)?;
        impact
    };
    let digest = bind_effect_preview(tx, request, preview_impact(impact.clone())).await?;
    if request.dry_run {
        let preview = Preview {
            effects: vec![preview_effect(&impact)],
            digest,
        };
        return Ok((node_result(impact), Some(preview)));
    }

    let result = run(tx, owner_query, &envelope_json, &envelope.agent_id, false).await?;
    Ok((node_result(result), None))
}

async fn run<T: serde::de::DeserializeOwned + Send + Unpin + 'static>(
    tx: &mut PgConnection,
    owner_query: &'static str,
    request: &serde_json::Value,
    agent: &str,
    plan_only: bool,
) -> Result<T, Reply> {
    let result: sqlx::types::Json<T> = sqlx::query_scalar(owner_query)
        .bind(request)
        .bind(agent)
        .bind(plan_only)
        .fetch_one(tx)
        .await
        .map_err(translate_error)?;
    Ok(result.0)
}

pub(super) fn translate_error(error: sqlx::Error) -> Reply {
    let code = error.as_database_error().and_then(|db| db.code());
    refused(match code.as_deref() {
        Some("22007" | "22008" | "22023" | "22P02") => E::AdmInvalidParams,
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
