//! Accept a small SELECT grammar and execute only the corresponding fixed statement.
use super::{begin, check_deadline, db_error, parse};
use crate::{config::Config, policy::Policy, verifier};
use oteryn_admin_contracts::{
    DbQueryCharacter, DbQueryLevel, DbQueryReadParams, DbQueryReadResult, ErrorCode as E,
    Operation, Request,
};
use sqlx::PgPool;
use std::collections::BTreeSet;
use tokio::time::Instant;
use uuid::Uuid;

const OPERATION: Operation = Operation::DbQueryRead;
const MAX_ROWS: u16 = 5_000;
const PROJECTION: &[&str] = &[
    "select",
    "character_id",
    ",",
    "name",
    ",",
    "level",
    "from",
    "admin_read",
    ".",
    "sql_characters",
];

/// Only tokens in the allowlist are recognized. The accepted SQL is never sent
/// to PostgreSQL. An optional limit becomes a bound integer on the fixed query.
fn guard(sql: &str) -> Result<Option<u16>, E> {
    if sql.is_empty() || sql.len() > 1024 || !sql.is_ascii() {
        return Err(E::AdmInvalidParams);
    }
    let normalized = sql
        .to_ascii_lowercase()
        .replace(',', " , ")
        .replace('.', " . ");
    let tokens: Vec<_> = normalized.split_ascii_whitespace().collect();
    let suffix = tokens.strip_prefix(PROJECTION).ok_or(E::AdmInvalidParams)?;
    let suffix = suffix
        .strip_prefix(&["order", "by", "character_id"])
        .unwrap_or(suffix);
    match suffix {
        [] => Ok(None),
        ["limit", limit] if limit.bytes().all(|byte| byte.is_ascii_digit()) => {
            let limit: u16 = limit.parse().map_err(|_| E::AdmLimitExceeded)?;
            if (1..=MAX_ROWS).contains(&limit) {
                Ok(Some(limit))
            } else {
                Err(E::AdmLimitExceeded)
            }
        }
        _ => Err(E::AdmInvalidParams),
    }
}

pub(crate) fn check_request(
    request: &Request,
    config: &Config,
    policy: &Policy,
) -> Result<Uuid, E> {
    if request.dry_run {
        return Err(E::AdmInvalidParams);
    }
    let world = request
        .target
        .world_id
        .as_deref()
        .ok_or(E::AdmInvalidParams)?;
    let id = Uuid::parse_str(world).map_err(|_| E::AdmInvalidParams)?;
    if id.to_string() != world {
        return Err(E::AdmInvalidParams);
    }
    let rule = policy
        .operations
        .get(OPERATION.name())
        .ok_or(E::AdmForbidden)?;
    if !rule.worlds.contains(world) || !rule.allowed_permissions.contains(&request.actor.permission)
    {
        return Err(E::AdmForbidden);
    }
    if !config.worlds.iter().any(|allowed| allowed == world) {
        return Err(E::AdmTargetNotFound);
    }
    Ok(id)
}

pub(crate) fn authorize_receipt(
    request: &Request,
    config: &Config,
    policy: &Policy,
    advertised: &BTreeSet<String>,
    now: i64,
) -> Result<(), E> {
    let operation = verifier::authenticate(request, policy, advertised, now)?;
    verifier::authorize(
        request,
        policy,
        operation,
        &verifier::Evidence::default(),
        now,
    )?;
    check_request(request, config, policy)?;
    Ok(())
}

pub(crate) async fn execute(
    request: &Request,
    config: &Config,
    policy: &Policy,
    pool: Option<&PgPool>,
    deadline: Instant,
) -> Result<DbQueryReadResult, E> {
    let world = check_request(request, config, policy)?;
    let DbQueryReadParams { sql } = parse(&request.params)?;
    let limit = guard(&sql)?;
    let fetch_limit = i64::from(limit.unwrap_or(MAX_ROWS + 1));
    let mut tx = begin(pool.ok_or(E::AdmTargetUnavailable)?, deadline).await?;

    sqlx::query("SET LOCAL ROLE oteryn_game_admin_sql_read")
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    sqlx::query(
        "SELECT pg_catalog.set_config('statement_timeout', '10s', true),
                pg_catalog.set_config('search_path', 'pg_catalog', true),
                pg_catalog.set_config('work_mem', '4MB', true)",
    )
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    check_deadline(deadline)?;

    let rows: Vec<(Uuid, String, Option<i64>)> = sqlx::query_as(
        "SELECT character_id, name, level FROM admin_read.sql_characters
         WHERE world_id = $1 ORDER BY character_id LIMIT $2",
    )
    .bind(world)
    .bind(fetch_limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(query_error)?;
    if rows.len() > usize::from(MAX_ROWS) {
        return Err(E::AdmLimitExceeded);
    }
    check_deadline(deadline)?;
    tx.commit().await.map_err(db_error)?;

    Ok(DbQueryReadResult {
        records: rows
            .into_iter()
            .map(|(character_id, name, level)| DbQueryCharacter {
                character_id: character_id.to_string(),
                name,
                level: level.map_or(DbQueryLevel::Unavailable, DbQueryLevel::Known),
            })
            .collect(),
    })
}

fn query_error(error: sqlx::Error) -> E {
    if let sqlx::Error::Database(db) = &error
        && db.code().as_deref() == Some("57014")
    {
        return E::AdmLimitExceeded;
    }
    db_error(error)
}

#[cfg(test)]
#[path = "sql_read_tests.rs"]
mod tests;
