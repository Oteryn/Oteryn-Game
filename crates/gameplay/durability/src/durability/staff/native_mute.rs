//! Native staff mutes retain signed operation evidence in the staff chain.
//! The current restriction and its lift live in the Game Enforcement store.
use crate::durability::DurabilityError;
use sqlx::PgConnection;

pub(super) async fn can_lift(
    connection: &mut PgConnection,
    environment: &str,
    sanction: &str,
    character: &[u8; 16],
) -> Result<bool, DurabilityError> {
    let found: Option<bool> = sqlx::query_scalar(
        "SELECT true FROM game_platform_enforcement_streams e
         JOIN game_character_roots r ON r.character_id=e.character_id AND r.account_id=e.account_id
         WHERE e.sanction_stream_id=game_staff_enforcement_id('mute',$1,$2::uuid)
           AND e.profile='STAFF_MUTE' AND e.native_staff_environment=$1
           AND e.character_id=encode($3,'hex')::uuid AND e.state='ACTIVE'
         FOR UPDATE OF e",
    )
    .bind(environment)
    .bind(sanction)
    .bind(character.as_slice())
    .fetch_optional(connection)
    .await?;
    Ok(found.is_some())
}

pub(super) async fn latest_end(
    connection: &mut PgConnection,
    character: &[u8; 16],
    environment: Option<&str>,
    include_adm: bool,
) -> Result<Option<i64>, DurabilityError> {
    sqlx::query_scalar(
        "SELECT e.expires_at_ms FROM game_platform_enforcement_streams e
         JOIN game_character_roots r ON r.character_id=e.character_id AND r.account_id=e.account_id
         WHERE e.character_id=encode($1,'hex')::uuid AND e.state='ACTIVE'
           AND ((e.profile='STAFF_MUTE' AND ($2::text IS NULL OR e.native_staff_environment=$2))
                OR ($3 AND e.profile='MUTE' AND e.admin_origin
                    AND e.effective_at_ms<=game_platform_enforcement_now_ms()))
         ORDER BY e.expires_at_ms DESC LIMIT 1",
    )
    .bind(character.as_slice())
    .bind(environment)
    .bind(include_adm)
    .fetch_optional(connection)
    .await
    .map_err(Into::into)
}
