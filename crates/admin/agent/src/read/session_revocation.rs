//! The status of one Platform account-security revocation, from the Game's own receipts.
use super::*;
use oteryn_admin_contracts::{SessionRevocationStatus, SessionRevocationStatusParams};
use sqlx::PgConnection;

pub(super) async fn status(
    conn: &mut PgConnection,
    target: &Target,
    worlds: &[String],
    params: SessionRevocationStatusParams,
) -> Result<SessionRevocationStatus, E> {
    let world = required(&target.world_id)?;
    if !worlds.iter().any(|id| id == world) {
        return Err(E::AdmTargetNotFound);
    }
    let status: Option<Json<SessionRevocationStatus>> =
        sqlx::query_scalar("SELECT admin_read.account_session_revocation_status($1, $2, $3)")
            .bind(uuid(world)?)
            .bind(uuid(params.account_id.as_str())?)
            .bind(uuid(params.revocation_id.as_str())?)
            .fetch_one(conn)
            .await
            .map_err(db_error)?;
    // An unknown account and a receipt of another account look the same.
    status
        .map(|Json(status)| status)
        .ok_or(E::AdmTargetNotFound)
}
