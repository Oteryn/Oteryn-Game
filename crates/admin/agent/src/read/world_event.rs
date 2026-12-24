//! The event instances of one World, from the Game's own scheduler records.
use super::*;
use oteryn_admin_contracts::EventInstancePage;
use sqlx::PgConnection;

pub(super) async fn instances(
    conn: &mut PgConnection,
    target: &Target,
    worlds: &[String],
    params: Page,
) -> Result<EventInstancePage, E> {
    let world = required(&target.world_id)?;
    if !worlds.iter().any(|id| id == world) {
        return Err(E::AdmTargetNotFound);
    }
    let Json(page) = sqlx::query_scalar("SELECT admin_read.event_instances($1, $2, $3)")
        .bind(uuid(world)?)
        .bind(optional_uuid(params.cursor.as_deref())?)
        .bind(i32::from(params.limit))
        .fetch_one(conn)
        .await
        .map_err(db_error)?;
    Ok(page)
}
