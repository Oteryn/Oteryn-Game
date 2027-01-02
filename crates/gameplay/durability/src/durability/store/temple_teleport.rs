//! A settled Temple Teleport waits for the buyer's next login, which enters at
//! the home temple and burns the purchase with the position it saves.
use sqlx::{Postgres, Transaction};

/// The oldest settled purchase no login has used yet.
pub(in crate::durability) async fn waiting(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    world: &[u8; 16],
) -> Result<Option<[u8; 16]>, sqlx::Error> {
    let purchase: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(p.purchase_id) FROM game_store_service_purchases p
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND p.kind='TEMPLE_TELEPORT' AND p.operation_id IS NOT NULL
           AND NOT EXISTS(SELECT 1 FROM game_store_temple_teleport_uses u WHERE u.purchase_id=p.purchase_id)
         ORDER BY p.purchase_id LIMIT 1",
    )
    .bind(character.as_slice())
    .bind(world.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    purchase
        .map(|purchase| {
            purchase
                .try_into()
                .map_err(|_| sqlx::Error::Protocol("invalid Store purchase id".into()))
        })
        .transpose()
}

/// Burn `purchase` for this login. The caller writes the position in the same transaction.
pub(in crate::durability) async fn consume(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    session: &[u8; 16],
    purchase: &[u8; 16],
) -> Result<bool, sqlx::Error> {
    let used = sqlx::query(
        "INSERT INTO game_store_temple_teleport_uses(purchase_id,game_session_id)
         SELECT p.purchase_id,encode($2,'hex')::uuid FROM game_store_service_purchases p
         WHERE p.purchase_id=encode($3,'hex')::uuid AND p.character_id=encode($1,'hex')::uuid
           AND p.kind='TEMPLE_TELEPORT' AND p.operation_id IS NOT NULL
         ON CONFLICT DO NOTHING",
    )
    .bind(character.as_slice())
    .bind(session.as_slice())
    .bind(purchase.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(used.rows_affected() == 1)
}
