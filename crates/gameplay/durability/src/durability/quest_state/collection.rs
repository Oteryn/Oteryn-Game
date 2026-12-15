//! COLLECT reads the fenced custody owner after a committed native Item move or reward MINT.
use super::*;
use oteryn_gameplay_quests::quest::authored_bindings::collection::Collection;

pub(super) async fn carried(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: &[u8],
    world: crate::foundation::WorldId,
    collection: &Collection,
) -> StoredResult<Vec<sqlx::postgres::PgRow>> {
    let keys: Vec<_> = collection
        .items
        .iter()
        .filter(|item| item.map_source.is_none())
        .map(|item| item.item.as_str())
        .collect();
    let rows = sqlx::query("SELECT i.definition_production_key,i.quantity,coalesce(k.key_number,0)::bigint AS key_number FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item LEFT JOIN game_item_keys k ON k.item_instance_id=i.item_instance_id WHERE i.lifecycle=1 AND i.definition_family='Item' AND i.definition_production_key=ANY($3::text[]) ORDER BY i.item_instance_id LIMIT 501")
        .bind(character).bind(world.as_bytes().as_slice()).bind(keys).fetch_all(&mut **tx).await?;
    if rows.len() > 500 {
        return Ok(Vec::new());
    }
    Ok(rows)
}

pub(super) async fn satisfies(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, character: &[u8;16], world: crate::foundation::WorldId, command: CommandRef, collection: &Collection, rows: &[sqlx::postgres::PgRow]) -> StoredResult<bool> {
    for required in &collection.items {
        if let Some(source) = required.map_source {
            let picked = super::credited_map_pickup_quantity(
                tx,
                character,
                world.as_bytes(),
                source,
                &required.item,
                Some(command),
            )
            .await?;
            if picked < i64::from(required.count) {
                return Ok(false);
            }
            continue;
        }
        let mut needed = i64::from(required.count);
        for row in rows {
            if row.try_get::<&str, _>("definition_production_key")? == required.item
                && required.key_number.is_none_or(|number| {
                    row.try_get::<i64, _>("key_number").ok() == Some(i64::from(number))
                })
            {
                let quantity: i64 = row.try_get("quantity")?;
                needed -= needed.min(quantity);
            }
        }
        if needed != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}
