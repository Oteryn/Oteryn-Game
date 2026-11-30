//! Carried quantities and source-bound pickup credit for quest requirements.
use crate::durability::{DurabilityError, character_progression::CurrentCharacterGameplayFence};
use crate::foundation::CommandRef;
use oteryn_gameplay_quests::quest::reward_callbacks::CarriedItemRequirement;
use sqlx::{PgConnection, Row};

/// The live Character root serializes custody while checking a quest requirement.
pub(super) async fn holds(
    connection: &mut PgConnection,
    fence: CurrentCharacterGameplayFence,
    required: &[CarriedItemRequirement],
) -> Result<bool, DurabilityError> {
    let keys: Vec<_> = required.iter().map(|r| r.item.as_str()).collect();
    let character = fence.character_id.as_bytes();
    let world = fence.runtime_scope.world_id();
    let rows = sqlx::query(
        "SELECT i.definition_production_key, i.quantity
           FROM game_quest_callback_carried(encode($1,'hex')::uuid, encode($2,'hex')::uuid) c
           JOIN game_item_instances i ON i.item_instance_id = c.item
          WHERE i.lifecycle = 1 AND i.definition_family = 'Item'
            AND i.definition_production_key = ANY($3::text[])
          ORDER BY i.item_instance_id LIMIT 501 FOR UPDATE OF i",
    )
    .bind(character.as_slice())
    .bind(world.as_bytes().as_slice())
    .bind(keys)
    .fetch_all(&mut *connection)
    .await?;
    if rows.len() > 500 {
        return Ok(false);
    }
    for requirement in required {
        let mut needed = i64::from(requirement.count);
        for row in &rows {
            if row.try_get::<&str, _>("definition_production_key")? == requirement.item {
                let quantity: i64 = row.try_get("quantity")?;
                needed -= needed.min(quantity);
            }
        }
        if needed != 0 {
            return Ok(false);
        }
        if let Some(source) = requirement.map_source
            && credited_map_pickup_quantity(
                connection,
                character,
                world.as_bytes(),
                source,
                &requirement.item,
                None,
            )
            .await?
                < i64::from(requirement.count)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Read quest credit from the immutable move receipt committed with carried custody.
/// The first move from the minted Ground state has revision one. It can merge the
/// item and can belong to a different command or character than materialization.
/// Later drops, relocations and repickups cannot supply that first-move proof.
/// One hundred positive pickups suffice for the largest admitted quest requirement.
pub async fn credited_map_pickup_quantity(
    connection: &mut PgConnection,
    character: &[u8; 16],
    world: &[u8; 16],
    placement_key: u64,
    item: &str,
    command: Option<CommandRef>,
) -> Result<i64, DurabilityError> {
    // Collection admission probes the current move by its unique CommandRef.
    // The existing owned-item requirement can inspect bounded historical credit.
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity), 0)::bigint FROM (
             SELECT m.quantity
               FROM game_map_item_mint_receipts m
               JOIN game_item_loop_move_lines l ON l.item_instance_id = m.item_instance_id
               JOIN game_item_loop_move_receipts r ON r.transaction_id = l.transaction_id
              WHERE r.character_id = encode($1,'hex')::uuid
                AND m.world_id = encode($2,'hex')::uuid
                AND r.world_id = m.world_id AND r.channel_id = m.channel_id
                AND m.placement_key = $3::text::numeric
                AND m.definition_production_key = $4
                AND r.operation = 5 AND l.from_kind = 3
                AND l.state_revision_before = 1 AND l.quantity_before = m.quantity
                AND (l.definition_family, l.definition_production_key, l.definition_revision_ref)
                    = (m.definition_family, m.definition_production_key, m.definition_revision_ref)
                AND ($5::bytea IS NULL OR
                     (r.game_session_id = encode($5,'hex')::uuid AND r.command_id = $6::text::numeric))
              LIMIT 100
         ) successful_pickups",
    )
    .bind(character.as_slice())
    .bind(world.as_slice())
    .bind(placement_key.to_string())
    .bind(item)
    .bind(command.map(|command| command.game_session_id().as_bytes().to_vec()))
    .bind(command.map(|command| command.command_id().get().to_string()))
    .fetch_one(connection)
    .await?)
}
