//! Empty the selected carried vessel without consuming or replacing the item.
use super::*;
use crate::durability::item_use::{ItemUseError, fluid::empty_for_quest};

pub(in crate::durability) async fn empty(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    command: crate::foundation::CommandRef,
    item: [u8; 16],
    tool: &oteryn_gameplay_quests::quest::world_callbacks::ItemOnTarget,
) -> Result<bool, DurabilityError> {
    let Some(subtype) = tool.source_fluid_subtype.filter(|v| *v != 0) else {
        return Ok(false);
    };
    let row = sqlx::query(
        "SELECT c.kind,c.location,i.item_instance_id::text AS item,to_jsonb(i) AS before_item
      FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
      JOIN game_item_instances i ON i.item_instance_id=c.item
      WHERE i.item_instance_id=encode($3,'hex')::uuid AND i.lifecycle=1 AND i.quantity=1
        AND i.definition_family='Item' AND i.definition_production_key=$4 FOR UPDATE OF i",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(item.as_slice())
    .bind(&tool.item)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(false);
    };
    let input = Input {
        item: row.try_get("item")?,
        before: row.try_get("before_item")?,
        location: row.try_get("location")?,
        kind: row.try_get("kind")?,
        quantity: 1,
        count: 1,
        replacement: None,
    };
    lock_location(tx, &input).await?;
    let transaction: sqlx::types::Uuid = sqlx::query_scalar("SELECT game_character_uuid_v7()")
        .fetch_one(&mut **tx)
        .await?;
    match empty_for_quest(
        tx,
        &fence.item_fence(),
        command.command_id().get(),
        *transaction.as_bytes(),
        item,
        subtype,
    )
    .await
    {
        Ok(result) => Ok(result),
        Err(ItemUseError::Unavailable(error)) => Err(error),
        Err(_) => Err(DurabilityError::InvalidStoredState),
    }
}
