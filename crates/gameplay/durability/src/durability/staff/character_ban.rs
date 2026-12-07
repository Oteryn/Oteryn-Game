//! Native signed ban and lift under the staff transaction's admission relation fence.
use super::rules::{Action, Request};
use crate::durability::DurabilityError;
use oteryn_protocol_oteryn::staff::StaffCode;
use sqlx::{Postgres, Transaction};

pub(super) async fn precondition(
    tx: &mut Transaction<'_, Postgres>,
    environment: &str,
    action: &Action,
) -> Result<Option<StaffCode>, DurabilityError> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(
             SELECT FROM game_staff_bans b
             JOIN game_platform_enforcement_streams e
               ON e.sanction_stream_id = game_staff_enforcement_id('ban',b.environment,b.sanction_id)
             WHERE b.environment=$1 AND b.character_id=$2::uuid
               AND e.profile='BAN_CHARACTER' AND e.account_id=b.account_id AND e.character_id=b.character_id
               AND e.state IN ('PENDING','ACTIVE')
               AND e.expires_at_ms > floor(extract(epoch FROM transaction_timestamp())*1000)::bigint
         )",
    )
    .bind(environment)
    .bind(action.character_id())
    .fetch_one(&mut **tx)
    .await?;
    Ok(match action {
        Action::Ban { .. } if active => Some(StaffCode::AlreadyBanned),
        Action::Unban { .. } if !active => Some(StaffCode::AlreadyReleased),
        _ => None,
    })
}

pub(super) async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    environment: &str,
    request: &Request,
    now: u64,
) -> Result<(), DurabilityError> {
    let target = request.action.character_id();
    match request.action {
        Action::Ban { .. } => {
            // Migration 3671 installs the authoritative enforcement row from this
            // signed effect evidence in the same transaction.
            sqlx::query(
                "INSERT INTO game_staff_bans(environment,sanction_id,account_id,character_id,starts_at_ms,ends_at_ms)
                 SELECT $1,$2::uuid,account_id,character_id,$4,$5 FROM game_character_roots WHERE character_id=$3::uuid",
            )
            .bind(environment)
            .bind(&request.operation_id)
            .bind(target)
            .bind(now as i64)
            .bind((now + request.action.duration_ms()) as i64)
            .execute(&mut **tx)
            .await?;
            sqlx::query(
                "INSERT INTO game_staff_disconnects(environment,operation_id,game_session_id)
                 SELECT $1,$2::uuid,game_session_id FROM game_durability_reconnect_sessions
                 WHERE character_id=$3::uuid AND session_state IN (1,2)",
            )
            .bind(environment)
            .bind(&request.operation_id)
            .bind(target)
            .execute(&mut **tx)
            .await?;
        }
        Action::Unban { .. } => {
            sqlx::query(
                "UPDATE game_staff_bans b SET lift_operation_id=$3::uuid,lifted_at_ms=$4
                 FROM game_platform_enforcement_streams e
                 WHERE b.environment=$1 AND b.character_id=$2::uuid
                   AND e.sanction_stream_id=game_staff_enforcement_id('ban',b.environment,b.sanction_id)
                   AND e.profile='BAN_CHARACTER' AND e.account_id=b.account_id AND e.character_id=b.character_id
                   AND e.state IN ('PENDING','ACTIVE')
                   AND e.expires_at_ms > floor(extract(epoch FROM transaction_timestamp())*1000)::bigint",
            )
            .bind(environment)
            .bind(target)
            .bind(&request.operation_id)
            .bind(now as i64)
            .execute(&mut **tx)
            .await?;
        }
        _ => return Err(DurabilityError::InvalidStoredState),
    }
    Ok(())
}
