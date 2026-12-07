//! The ADM channel reads Character Authority's bounded, private evidence view.
use super::{begin, db_error, parse, required};
use oteryn_admin_contracts::{
    CharacterDeletionStatus, CharacterDeletionStatusParams, ErrorCode as E, Request,
};
use serde::Deserialize;
use sqlx::{PgPool, types::Json};
use tokio::time::Instant;
use uuid::Uuid;

pub(crate) fn validate(request: &Request) -> Result<(), E> {
    let params = parse::<CharacterDeletionStatusParams>(&request.params)?;
    let schedule = canonical_uuid(&params.schedule_operation_id)?;
    if schedule.get_version_num() != 7
        || schedule.get_variant() != uuid::Variant::RFC4122
        || params.case_ref.is_empty()
        || params.case_ref.len() > 128
        || !params
            .case_ref
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
        || request.dry_run
        || !request.approvals.is_empty()
    {
        return Err(E::AdmInvalidParams);
    }
    Ok(())
}

fn canonical_uuid(text: &str) -> Result<Uuid, E> {
    Uuid::parse_str(text)
        .ok()
        .filter(|id| !id.is_nil() && id.to_string() == text)
        .ok_or(E::AdmInvalidParams)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Observation {
    Status(CharacterDeletionStatus),
    Refusal(E),
}

async fn observe(
    request: &Request,
    pool: Option<&PgPool>,
    deadline: Instant,
) -> Result<Observation, E> {
    let target = &request.target;
    let world = canonical_uuid(required(&target.world_id)?)?;
    let account = canonical_uuid(required(&target.account_ref)?)?;
    let character = canonical_uuid(required(&target.character_id)?)?;
    let params = parse::<CharacterDeletionStatusParams>(&request.params)?;
    let schedule = canonical_uuid(&params.schedule_operation_id)?;
    let pool = pool.ok_or(E::DeletionStatusUnavailable)?;
    let map_error = |error| match error {
        E::AdmTargetUnavailable => E::DeletionStatusUnavailable,
        error => error,
    };
    let mut tx = begin(pool, deadline).await.map_err(map_error)?;
    let Json(observation) =
        sqlx::query_scalar("SELECT admin_read.character_deletion_status($1, $2, $3, $4)")
            .bind(world)
            .bind(account)
            .bind(character)
            .bind(schedule)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error)
            .map_err(map_error)?;
    tx.commit().await.map_err(db_error).map_err(map_error)?;
    Ok(observation)
}

pub(crate) async fn execute(
    request: &Request,
    pool: Option<&PgPool>,
    deadline: Instant,
) -> Result<CharacterDeletionStatus, E> {
    match observe(request, pool, deadline).await? {
        Observation::Status(status) => Ok(status),
        Observation::Refusal(code) => Err(code),
    }
}

pub(crate) async fn recheck_replay_scope(
    request: &Request,
    pool: Option<&PgPool>,
    deadline: Instant,
) -> Result<(), E> {
    match observe(request, pool, deadline).await? {
        Observation::Status(_)
        | Observation::Refusal(E::DeletionScheduleSuperseded | E::DeletionStatusUnavailable) => {
            Ok(())
        }
        Observation::Refusal(code) => Err(code),
    }
}
