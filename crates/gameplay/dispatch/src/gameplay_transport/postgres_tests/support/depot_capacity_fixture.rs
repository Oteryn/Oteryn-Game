use super::TestResult;
use crate::domain::CharacterId;

pub(super) async fn fill(
    pool: &sqlx::PgPool,
    character: CharacterId,
    item: [u8; 16],
    limit: i64,
) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH copies AS (
            INSERT INTO game_item_instances (item_instance_id,world_id,definition_family,
                definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            SELECT game_character_uuid_v7(),world_id,definition_family,definition_production_key,
                definition_revision_ref,quantity,1,game_character_uuid_v7()
            FROM game_item_instances, generate_series(1,$1::bigint)
            WHERE item_instance_id=encode($2,'hex')::uuid RETURNING item_instance_id,world_id
        )
        INSERT INTO game_item_character_depot_locations
            (item_instance_id,world_id,character_id,town_id,box_number,ordinal)
        SELECT item_instance_id,world_id,encode($3,'hex')::uuid,0,17,
            row_number() OVER (ORDER BY item_instance_id) FROM copies",
    )
    .bind(limit)
    .bind(item.as_slice())
    .bind(character.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_depot_box_counters
            (character_id,town_id,box_number,next_ordinal,committed)
         SELECT character_id,town_id,box_number,max(ordinal)+1,count(*)
         FROM game_item_character_depot_locations WHERE character_id=encode($1,'hex')::uuid
         GROUP BY character_id,town_id,box_number",
    )
    .bind(character.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
