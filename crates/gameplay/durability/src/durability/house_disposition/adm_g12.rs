//! ADM moderation uses the physical House disposition owner and its native audit.
use super::*;
use serde::Deserialize;
use sqlx::types::Json;

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Stage {
    Native,
    Waiting,
    Authorized {
        stage_id: String,
        decision: i64,
        reset: bool,
        release: bool,
    },
}

pub(super) async fn candidates(
    tx: &mut Transaction<'_, Postgres>,
    scope: &Value,
    mut current: Vec<String>,
) -> std::result::Result<Vec<String>, DurabilityError> {
    if installed(tx).await? {
        let admin: Vec<String> =
            sqlx::query_scalar("SELECT game_house_admin_candidates($1::text::uuid)")
                .bind(world(scope)?)
                .fetch_all(&mut **tx)
                .await?;
        for id in admin {
            if !current.contains(&id) {
                current.push(id);
            }
        }
    }
    Ok(current)
}

pub(super) async fn advance(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: &Value,
    operation: &str,
) -> std::result::Result<(), DurabilityError> {
    let mode = if installed(tx).await? {
        begin(tx, scope, operation).await?
    } else {
        Stage::Native
    };
    match mode {
        Stage::Waiting => Ok(()),
        Stage::Native => {
            if advance_once(tx, node, scope, operation).await? {
                release_native(tx, node, scope).await?;
            }
            Ok(())
        }
        Stage::Authorized {
            stage_id,
            decision,
            reset,
            release,
        } => {
            if !advance_once(tx, node, scope, operation).await? {
                return Err(DurabilityError::Unavailable);
            }
            if release {
                if reset {
                    let released: bool =
                        sqlx::query_scalar("SELECT game_house_admin_reset_release($1::text::uuid)")
                            .bind(operation)
                            .fetch_one(&mut **tx)
                            .await?;
                    if !released {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                } else {
                    release_native(tx, node, scope).await?;
                }
            }
            finish(tx, operation, &stage_id, decision).await
        }
    }
}

async fn advance_once(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: &Value,
    operation: &str,
) -> std::result::Result<bool, DurabilityError> {
    let outcome = port(tx, node, "advance", scope).await?;
    if outcome.is_object() {
        let cancelled = outcome["cancelled_operation"]
            .as_str()
            .filter(|cancelled| *cancelled == operation)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let eviction = outcome["operation"]
            .as_str()
            .ok_or(DurabilityError::InvalidStoredState)?;
        for id in [cancelled, eviction] {
            let mut scope = scope.clone();
            scope["operation"] = id.into();
            audit::write(tx, node, &scope, id).await?;
        }
        // The replacement has its own lifecycle and must never release the
        // cancelled voluntary operation.
        return Ok(false);
    }
    let changed = outcome.as_bool() == Some(true);
    if changed {
        audit::write(tx, node, scope, operation).await?;
    }
    Ok(changed)
}

async fn release_native(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: &Value,
) -> std::result::Result<(), DurabilityError> {
    let release = port(tx, node, "release", scope).await?;
    if let Some(event) = release.get("event").and_then(Value::as_str) {
        super::super::house_sale::audit::write(tx, node, scope, event).await?;
    }
    Ok(())
}

async fn installed(
    tx: &mut Transaction<'_, Postgres>,
) -> std::result::Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT to_regprocedure('game_house_admin_stage(uuid,uuid)') IS NOT NULL",
    )
    .fetch_one(&mut **tx)
    .await?)
}

fn world(scope: &Value) -> std::result::Result<&str, DurabilityError> {
    scope["world"]
        .as_str()
        .ok_or(DurabilityError::InvalidStoredState)
}

async fn begin(
    tx: &mut Transaction<'_, Postgres>,
    scope: &Value,
    operation: &str,
) -> std::result::Result<Stage, DurabilityError> {
    let Json(stage) =
        sqlx::query_scalar("SELECT game_house_admin_stage($1::text::uuid,$2::text::uuid)")
            .bind(world(scope)?)
            .bind(operation)
            .fetch_one(&mut **tx)
            .await?;
    Ok(stage)
}

async fn finish(
    tx: &mut Transaction<'_, Postgres>,
    operation: &str,
    stage: &str,
    revision: i64,
) -> std::result::Result<(), DurabilityError> {
    let committed: bool = sqlx::query_scalar(
        "SELECT game_house_admin_complete_stage($1::text::uuid,$2::text::uuid,$3)",
    )
    .bind(operation)
    .bind(stage)
    .bind(revision)
    .fetch_one(&mut **tx)
    .await?;
    if !committed {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}
