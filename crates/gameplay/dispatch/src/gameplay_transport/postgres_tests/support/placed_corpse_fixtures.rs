//! A corpse whose MINT is stored, as another place, killer and age need it.
use super::TestResult;

/// Put `corpse` on `cell`, with `top` as the one who did the most damage, `age` milliseconds ago.
pub(super) async fn fixture_corpse(
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    cell: [u8; 10],
    top: [u8; 16],
    age: i64,
) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_ground_locations SET spatial_position=$2 WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).bind(cell.as_slice()).execute(&mut *tx).await?;
    // Move the mint clock and its source stages together, keeping their original offsets.
    sqlx::query(
        "WITH original AS (
             SELECT item_instance_id, materialized_at FROM game_item_mint_receipts
             WHERE item_instance_id=encode($1,'hex')::uuid
         ), shifted AS (
             UPDATE game_item_mint_receipts r
             SET corpse_top_damage_character_id=encode($2,'hex')::uuid,
                 materialized_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-$3
             FROM original WHERE r.item_instance_id=original.item_instance_id
             RETURNING r.item_instance_id, r.materialized_at-original.materialized_at AS delta
         )
         UPDATE game_spell_field_temporal_schedules s
         SET expires_at_unix_ms=s.expires_at_unix_ms+shifted.delta
         FROM shifted WHERE s.item_instance_id=shifted.item_instance_id AND s.source_ordinal=0",
    )
    .bind(corpse.as_slice())
    .bind(top.as_slice())
    .bind(age)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
