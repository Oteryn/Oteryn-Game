//! Game-owned authority checks for ADM durable owners.
use serde_json::Value;
use sqlx::{PgConnection, types::Json};

#[derive(Debug)]
pub enum AuthorityError {
    Forbidden,
    Expired,
    Database(sqlx::Error),
}

/// Checks the authenticated intent against all resolved targets and records the
/// decision in the caller's effect transaction. Keep the transaction open until
/// the effect and durable receipt have committed together.
pub async fn authorize_effect(
    tx: &mut PgConnection,
    request: &Value,
    targets: &[Value],
) -> Result<(), AuthorityError> {
    check(tx, request, targets, true).await
}

/// ADM-01 executors preserve their existing policy until the deployment
/// provisions its first Game authority snapshot.
pub async fn authorize_legacy_effect(
    tx: &mut PgConnection,
    request: &Value,
    targets: &[Value],
) -> Result<(), AuthorityError> {
    check(tx, request, targets, false).await
}

async fn check(
    tx: &mut PgConnection,
    request: &Value,
    targets: &[Value],
    required: bool,
) -> Result<(), AuthorityError> {
    let decision: String = sqlx::query_scalar("SELECT game_admin_authorize_effect($1,$2,$3)")
        .bind(Json(request))
        .bind(Json(targets))
        .bind(required)
        .fetch_one(tx)
        .await
        .map_err(AuthorityError::Database)?;
    match decision.as_str() {
        "authorized" => Ok(()),
        "disabled" if !required => Ok(()),
        "expired" => Err(AuthorityError::Expired),
        _ => Err(AuthorityError::Forbidden),
    }
}

/// A deadline raised by the deferred database constraint proves rollback.
pub fn authority_deadline_elapsed(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|db| db.code().as_deref() == Some("AD001"))
}
