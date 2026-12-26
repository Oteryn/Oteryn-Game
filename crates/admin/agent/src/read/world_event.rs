//! The event definitions and instances of one World, from the Game's own scheduler records.
use super::*;
use oteryn_admin_contracts::{EventDefinitionPage, EventInstancePage};
use sqlx::PgConnection;

const MAX_RAID_KEY_BYTES: usize = 512;

pub(super) async fn definitions(
    conn: &mut PgConnection,
    target: &Target,
    worlds: &[String],
    params: Page,
) -> Result<EventDefinitionPage, E> {
    let world = required(&target.world_id)?;
    if !worlds.iter().any(|id| id == world) {
        return Err(E::AdmTargetNotFound);
    }
    if params
        .cursor
        .as_ref()
        .is_some_and(|key| key.is_empty() || key.len() > MAX_RAID_KEY_BYTES || key.contains('\0'))
    {
        return Err(E::AdmInvalidParams);
    }
    let Json(page) = sqlx::query_scalar("SELECT admin_read.event_definitions($1, $2, $3)")
        .bind(uuid(world)?)
        .bind(params.cursor)
        .bind(i32::from(params.limit))
        .fetch_one(conn)
        .await
        .map_err(db_error)?;
    Ok(page)
}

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
