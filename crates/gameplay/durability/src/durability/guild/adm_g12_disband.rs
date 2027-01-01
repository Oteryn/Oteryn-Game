//! Staff-initiated disband uses the native World owner and a current stage decision.
use super::{GuildDisbandOutcome, GuildDisbandTransaction, Postgres, Result, Transaction, invalid};
use serde::Deserialize;
use serde_json::json;
use sqlx::types::Json;

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Stage {
    Native,
    Waiting,
    Authorized { stage_id: String, decision: i64 },
}

impl Stage {
    pub(super) async fn begin(
        tx: &mut Transaction<'_, Postgres>,
        context: &GuildDisbandTransaction,
    ) -> Result<Self> {
        let installed: bool = sqlx::query_scalar(
            "SELECT to_regprocedure('game_guild_admin_disband_stage(uuid,uuid)') IS NOT NULL",
        )
        .fetch_one(&mut **tx)
        .await?;
        if !installed {
            return Ok(Self::Native);
        }
        let Json(stage) = sqlx::query_scalar(
            "SELECT game_guild_admin_disband_stage(encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
        )
        .bind(context.world_id().as_bytes().as_slice())
        .bind(context.guild_id().as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
        Ok(stage)
    }

    pub(super) async fn finish(
        self,
        tx: &mut Transaction<'_, Postgres>,
        outcome: GuildDisbandOutcome,
    ) -> Result<GuildDisbandOutcome> {
        let Self::Authorized { stage_id, decision } = self else {
            return Ok(outcome);
        };
        let result = match outcome {
            GuildDisbandOutcome::Advanced { step: 1, .. } => json!({"outcome":"paid"}),
            GuildDisbandOutcome::Advanced { step, removed } => {
                json!({"outcome":"removed", "step":step, "removed":removed})
            }
            GuildDisbandOutcome::Disbanded { revision } => {
                json!({"outcome":"disbanded", "revision":revision.to_string()})
            }
            _ => return Err(invalid()),
        };
        let committed: bool = sqlx::query_scalar(
            "SELECT game_admin_commit_effect_stage($1::text::uuid,$2,$3) IS NOT NULL",
        )
        .bind(stage_id)
        .bind(decision)
        .bind(Json(result))
        .fetch_one(&mut **tx)
        .await?;
        if !committed {
            return Err(invalid());
        }
        Ok(outcome)
    }
}
