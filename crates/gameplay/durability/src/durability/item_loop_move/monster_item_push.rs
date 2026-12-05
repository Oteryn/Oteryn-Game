//! Whole-item pushes use the same custody writer and quantity/version guards as player moves.
use super::*;
use crate::durability::spell_item_transaction::{
    SpellItemScopeAuthority, alternate_ground_cell, check_scope_transaction,
};
use crate::durability::spell_items_abi::{DurableTileItem, DurableTileItems};
use crate::foundation::{ExactActorRef, MovementLocalPosition};

pub struct MonsterGroundPush<'a> {
    pub item: &'a DurableTileItem,
    pub destination: Option<MovementLocalPosition>,
}

pub async fn push_monster_ground_items_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    actor: ExactActorRef,
    source: &DurableTileItems,
    pushes: &[MonsterGroundPush<'_>],
) -> Result<usize, SpellItemError> {
    check_scope_transaction(tx, authority).await?;
    let scope = authority.runtime_scope();
    let generation = authority.generation();
    if actor.runtime_scope() != scope
        || actor.scope_generation().get() != generation
        || source.ownership_generation != generation
    {
        return Err(SpellItemError::Rejected("monster push scope"));
    }
    let world = *scope.world_id().as_bytes();
    let (kind, channel, instance) = ground_scope_columns(scope);
    let alternate = alternate_ground_cell(&source.target);
    let (other_cell, other_map) = alternate
        .as_ref()
        .map(|(cell, map)| (cell.as_slice(), map.as_str()))
        .unzip();
    let mut changed = 0;
    for push in pushes {
        let item = push.item;
        if !source.items.contains(item) {
            return Err(SpellItemError::Rejected("monster push cohort"));
        }
        let Some((_, quantity, revision)) = lock_live_item(tx, item.item_instance_id, world)
            .await
            .map_err(|_| SpellItemError::Rejected("monster push item lock"))?
        else {
            return Err(SpellItemError::Rejected("monster push item gone"));
        };
        if revision != item.state_revision {
            return Err(SpellItemError::Rejected("monster push item revision"));
        }
        if push.destination.is_none()
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM game_item_mint_receipts
                   WHERE item_instance_id=encode($1,'hex')::uuid
                     AND loot_purpose_key='CORPSE_MATERIALIZATION')",
            )
            .bind(item.item_instance_id.as_slice())
            .fetch_one(&mut **tx)
            .await?
        {
            continue;
        }
        changed += 1;
        // Preserve the source's address encoding. Native and ordinary bundle
        // Ground use opposite floor signs, and the push stays on the same floor.
        let xy = push
            .destination
            .map(|at| [at.x.to_be_bytes(), at.y.to_be_bytes()].concat());
        let row = sqlx::query(
            "INSERT INTO game_monster_item_push_receipts (
                transaction_id,item_instance_id,actor_placement,before_item,before_ground,
                destination,blocks_movement,blocks_projectile,immovable_block_solid)
             SELECT game_character_uuid_v7(),i.item_instance_id,$2,to_jsonb(i),to_jsonb(g),
                    $3::bytea || substring(g.spatial_position from 9),$4,$5,$6
             FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id,world_id)
             WHERE i.item_instance_id=encode($1,'hex')::uuid AND g.world_id=encode($7,'hex')::uuid
               AND g.scope_kind=$8 AND g.channel_id IS NOT DISTINCT FROM encode($9,'hex')::uuid
               AND g.instance_id IS NOT DISTINCT FROM encode($10,'hex')::uuid
               AND g.runtime_scope_ownership_generation=$11::text::numeric
               AND g.stack_ordinal=$12 AND (g.spatial_position,g.map_revision)
                 IN (($13,$14),($15,$16))
             RETURNING transaction_id::text,destination,
                (before_ground->>'corpse_ref')::bytea AS corpse_ref,
                before_ground->>'map_revision' AS map_revision,
                before_ground->>'content_revision' AS content_revision,
                (before_ground->>'native_room_placement_context')::bytea AS placement_context",
        )
        .bind(item.item_instance_id.as_slice())
        .bind(actor.placement_identity().as_slice())
        .bind(xy)
        .bind(item.blocks_movement)
        .bind(item.blocks_projectile)
        .bind(item.immovable_block_solid)
        .bind(world.as_slice())
        .bind(kind)
        .bind(channel.map(|id| id.to_vec()))
        .bind(instance.map(|id| id.to_vec()))
        .bind(generation.to_string())
        .bind(i64::try_from(item.top_down_ordinal)
            .map_err(|_| SpellItemError::Rejected("monster push stack ordinal"))?)
        .bind(&source.target.spatial_position)
        .bind(&source.target.map_revision)
        .bind(other_cell)
        .bind(other_map)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(SpellItemError::Rejected("monster push Ground changed"))?;
        let transaction = uuid_text(&row.try_get::<String, _>("transaction_id")?)
            .map_err(|_| SpellItemError::Rejected("monster push transaction identity"))?;
        let moved = push.destination.is_some();
        if !moved {
            retire_push_contents(tx, transaction).await?;
        }
        sqlx::query(REMOVE_GROUND_LOCATION)
            .bind(item.item_instance_id.as_slice())
            .execute(&mut **tx)
            .await?;
        write_loop_item_successor(
            tx,
            item.item_instance_id,
            transaction,
            if moved { quantity } else { 0 },
        )
        .await?;
        if moved {
            let ground = GroundPlacement {
                spatial_position: row.try_get("destination")?,
                corpse_ref: row.try_get("corpse_ref")?,
                map_revision: row.try_get("map_revision")?,
                content_revision: row.try_get("content_revision")?,
                native_room_placement_context: row.try_get("placement_context")?,
            };
            write_loop_ground(tx, scope, generation, item.item_instance_id, &ground).await?;
        }
    }
    if changed == 0 {
        return Ok(0);
    }
    // Prove this exact successor before any later step can touch the same item.
    sqlx::query(
        "SET CONSTRAINTS game_monster_item_push_receipt_proven,
        game_item_instance_change_proven, game_item_ground_removal_proven,
        game_item_ground_location_insert_proven, game_item_nested_entry_proven,
        game_item_corpse_entry_removal_proven IMMEDIATE",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "SET CONSTRAINTS game_monster_item_push_receipt_proven,
        game_item_instance_change_proven, game_item_ground_removal_proven,
        game_item_ground_location_insert_proven, game_item_nested_entry_proven,
        game_item_corpse_entry_removal_proven DEFERRED",
    )
    .execute(&mut **tx)
    .await?;
    Ok(changed)
}

async fn retire_push_contents(
    tx: &mut Transaction<'_, Postgres>,
    transaction: [u8; 16],
) -> Result<(), SpellItemError> {
    let children = sqlx::query_as::<_, (sqlx::types::Uuid, bool)>(
        "SELECT child.key::uuid, child.value->'corpse' <> 'null'::jsonb
         FROM game_monster_item_push_receipts r CROSS JOIN LATERAL jsonb_each(r.before_contents) child
         WHERE r.transaction_id = encode($1,'hex')::uuid ORDER BY child.key::uuid",
    )
    .bind(transaction.as_slice())
    .fetch_all(&mut **tx)
    .await?;
    for (child, corpse_entry) in children {
        let remove_location = if corpse_entry {
            REMOVE_CORPSE_ENTRY
        } else {
            REMOVE_NESTED_LOCATION
        };
        sqlx::query(remove_location)
            .bind(child.as_bytes().as_slice())
            .execute(&mut **tx)
            .await?;
        write_loop_item_successor(tx, *child.as_bytes(), transaction, 0).await?;
    }
    Ok(())
}
