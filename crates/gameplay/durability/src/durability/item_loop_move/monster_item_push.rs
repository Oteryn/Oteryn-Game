//! Fenced Ground transfers for one scheduled monster step.
use super::*;
use crate::durability::runtime_scope_assignment::{NodeIncarnationProof, assignment_scope_key};
use crate::durability::spell_item_transaction::{
    SpellItemScopeAuthority, alternate_ground_cell, check_scope_transaction,
};
use crate::durability::spell_items_abi::{DurableTileItem, DurableTileItems, SpellGroundTarget};
use crate::foundation::{ExactActorRef, MovementLocalPosition};

#[derive(Debug, Clone, Copy)]
pub struct MonsterGroundStep {
    pub actor: ExactActorRef,
    pub position_revision: u64,
    pub due_us: u64,
}

#[derive(Clone, Copy)]
pub struct MonsterGroundStack {
    pub item: [u8; 16],
    pub revision: u64,
    pub maximum: u16,
}

pub struct MonsterGroundPush<'a> {
    pub item: &'a DurableTileItem,
    pub destination: MovementLocalPosition,
    pub stack: Option<MonsterGroundStack>,
}

fn check_scope(
    authority: &SpellItemScopeAuthority,
    step: MonsterGroundStep,
) -> Result<(), SpellItemError> {
    if step.actor.runtime_scope() != authority.runtime_scope()
        || step.actor.scope_generation().get() != authority.generation()
    {
        return Err(SpellItemError::Rejected("monster push scope"));
    }
    Ok(())
}

pub async fn monster_ground_step_committed(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    step: MonsterGroundStep,
    source: &SpellGroundTarget,
) -> Result<bool, SpellItemError> {
    check_scope_transaction(tx, authority).await?;
    check_scope(authority, step)?;
    let (cells, maps) = source_addresses(source);
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_monster_item_push_receipts r
          WHERE r.actor_placement=$1 AND r.position_revision=$2::text::numeric
            AND r.step_due_us=$3::text::numeric AND r.created_xact_id<>pg_current_xact_id()
            AND EXISTS(SELECT 1 FROM unnest($4::bytea[],$5::text[]) source(cell,map)
                       WHERE (source.cell,source.map)=((r.before_ground->>'spatial_position')::bytea,r.before_ground->>'map_revision')))",
    )
    .bind(step.actor.placement_identity().as_slice())
    .bind(step.position_revision.to_string())
    .bind(step.due_us.to_string())
    .bind(cells)
    .bind(maps)
    .fetch_one(&mut **tx)
    .await?)
}

pub async fn monster_ground_item_movable(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    item: &DurableTileItem,
) -> Result<bool, SpellItemError> {
    check_scope_transaction(tx, authority).await?;
    Ok(
        sqlx::query_scalar("SELECT game_monster_item_push_movable(encode($1,'hex')::uuid)")
            .bind(item.item_instance_id.as_slice())
            .fetch_one(&mut **tx)
            .await?,
    )
}

/// Qualify the top down-item, including capacity and source attributes. A
/// compatible stack may still need one Ground slot for its unmerged remainder.
pub async fn monster_ground_matching_stack(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    item: &DurableTileItem,
    receiver: &DurableTileItem,
    maximum: u16,
) -> Result<Option<(MonsterGroundStack, bool)>, SpellItemError> {
    if item.definition != receiver.definition {
        return Ok(None);
    }
    check_scope_transaction(tx, authority).await?;
    let fully_merged = sqlx::query_scalar(
        "SELECT i.quantity <= $3-r.quantity FROM game_item_instances i, game_item_instances r
         WHERE i.item_instance_id=encode($1,'hex')::uuid AND r.item_instance_id=encode($2,'hex')::uuid
           AND EXISTS (SELECT 1 FROM game_monster_item_push_stack_profiles p
                        WHERE (p.definition_family,p.definition_key,p.definition_revision)
                            = (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                          AND p.stack_maximum=$3)
           AND i.lifecycle=1 AND r.lifecycle=1 AND r.quantity < $3 AND i.quantity <= $3
           AND game_monster_item_push_movable(r.item_instance_id)
           AND (game_monster_item_push_attributes(i.item_instance_id)-'15')
                =(game_monster_item_push_attributes(r.item_instance_id)-'15')
           AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id IN(i.item_instance_id,r.item_instance_id))
           AND NOT EXISTS(SELECT 1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id IN(i.item_instance_id,r.item_instance_id))",
    )
    .bind(item.item_instance_id.as_slice())
    .bind(receiver.item_instance_id.as_slice())
    .bind(i64::from(maximum))
    .fetch_optional(&mut **tx)
    .await?;
    Ok(fully_merged.map(|fully_merged| {
        (
            MonsterGroundStack {
                item: receiver.item_instance_id,
                revision: receiver.state_revision,
                maximum,
            },
            fully_merged,
        )
    }))
}

pub async fn push_monster_ground_items_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    node: &NodeIncarnationProof,
    step: MonsterGroundStep,
    source: &DurableTileItems,
    pushes: &[MonsterGroundPush<'_>],
) -> Result<usize, SpellItemError> {
    check_scope_transaction(tx, authority).await?;
    check_scope(authority, step)?;
    let scope = authority.runtime_scope();
    let generation = authority.generation();
    if source.ownership_generation != generation || pushes.len() > 20 {
        return Err(SpellItemError::Rejected("monster push cohort"));
    }
    let (cells, maps) = source_addresses(&source.target);
    for push in pushes {
        let item = push.item;
        if !source.items.contains(item)
            || source.target.spatial_position.get(8..)
                != Some(push.destination.floor.to_be_bytes().as_slice())
        {
            return Err(SpellItemError::Rejected("monster push cohort"));
        }
        let xy = [
            push.destination.x.to_be_bytes(),
            push.destination.y.to_be_bytes(),
        ]
        .concat();
        let receiver = push.stack.as_ref().map(|s| s.item.as_slice());
        let receiver_revision = push.stack.map(|s| s.revision.to_string());
        let maximum = push.stack.map(|s| i32::from(s.maximum));
        let ordinal = i64::try_from(item.top_down_ordinal)
            .map_err(|_| SpellItemError::Rejected("monster push stack ordinal"))?;
        let placement = step.actor.placement_identity();
        let replay: Option<bool> = sqlx::query_scalar(
            "SELECT substring(r.destination for 8)=$5
                 AND (r.before_item->>'state_revision')::numeric=$6::text::numeric
                 AND (r.before_ground->>'stack_ordinal')::bigint=$7
                 AND r.receiver_id IS NOT DISTINCT FROM encode($8,'hex')::uuid
                 AND (r.before_receiver->>'state_revision')::numeric IS NOT DISTINCT FROM $9::text::numeric
                 AND r.stack_maximum IS NOT DISTINCT FROM $10
                 AND EXISTS(SELECT 1 FROM unnest($11::bytea[],$12::text[]) source(cell,map)
                            WHERE (source.cell,source.map)=((r.before_ground->>'spatial_position')::bytea,r.before_ground->>'map_revision'))
             FROM game_monster_item_push_receipts r
             WHERE r.actor_placement=$1 AND r.position_revision=$2::text::numeric
                AND r.step_due_us=$3::text::numeric AND r.item_instance_id=encode($4,'hex')::uuid",
        )
        .bind(placement.as_slice())
        .bind(step.position_revision.to_string())
        .bind(step.due_us.to_string())
        .bind(item.item_instance_id.as_slice())
        .bind(&xy)
        .bind(item.state_revision.to_string())
        .bind(ordinal)
        .bind(receiver)
        .bind(&receiver_revision)
        .bind(maximum)
        .bind(&cells)
        .bind(&maps)
        .fetch_optional(&mut **tx)
        .await?;
        match replay {
            Some(true) => continue,
            Some(false) => return Err(SpellItemError::Rejected("conflicting monster push replay")),
            None => {}
        }
        let fact = node.fact();
        let row = sqlx::query(
            "SELECT transaction_id::text, destination, merge_quantity,
                    (before_item->>'quantity')::bigint AS quantity,
                    (before_receiver->>'quantity')::bigint AS receiver_quantity,
                    (before_ground->>'corpse_ref')::bytea AS corpse_ref,
                    before_ground->>'map_revision' AS map_revision,
                    before_ground->>'content_revision' AS content_revision,
                    (before_ground->>'native_room_placement_context')::bytea AS placement_context
              FROM game_monster_item_push_open(
                  $1, encode($2,'hex')::uuid, $3::text::numeric, $4, $5, $6::text::numeric, $7::text::numeric,
                  encode($8,'hex')::uuid, $9::text::numeric, $10, $11, $12, $13,
                  encode($14,'hex')::uuid, $15::text::numeric, $16, $17, $18::text::numeric)",
        )
        .bind(assignment_scope_key(scope).as_slice())
        .bind(fact.node_id().as_bytes().as_slice())
        .bind(fact.registration_revision().to_string())
        .bind(node.sql_possession_secret())
        .bind(placement.as_slice())
        .bind(step.position_revision.to_string())
        .bind(step.due_us.to_string())
        .bind(item.item_instance_id.as_slice())
        .bind(item.state_revision.to_string())
        .bind(ordinal)
        .bind(&cells)
        .bind(&maps)
        .bind(xy)
        .bind(receiver)
        .bind(receiver_revision)
        .bind(maximum)
        .bind([item.blocks_movement, item.blocks_projectile, item.immovable_block_solid].as_slice())
        .bind(generation.to_string())
        .fetch_one(&mut **tx)
        .await?;
        let transaction = uuid_text(&row.try_get::<String, _>("transaction_id")?)
            .map_err(|_| SpellItemError::Rejected("monster push transaction identity"))?;
        let merged = row.try_get::<i64, _>("merge_quantity")?;
        let remainder = u32::try_from(row.try_get::<i64, _>("quantity")? - merged)
            .map_err(|_| SpellItemError::Rejected("monster push quantity"))?;
        sqlx::query(REMOVE_GROUND_LOCATION)
            .bind(item.item_instance_id.as_slice())
            .execute(&mut **tx)
            .await?;
        write_loop_item_successor(tx, item.item_instance_id, transaction, remainder).await?;
        if let Some(stack) = push.stack {
            let quantity = u32::try_from(row.try_get::<i64, _>("receiver_quantity")? + merged)
                .map_err(|_| SpellItemError::Rejected("monster push stack quantity"))?;
            write_loop_item_successor(tx, stack.item, transaction, quantity).await?;
        }
        if remainder != 0 {
            let ground = GroundPlacement {
                spatial_position: row.try_get("destination")?,
                corpse_ref: row.try_get("corpse_ref")?,
                map_revision: row.try_get("map_revision")?,
                content_revision: row.try_get("content_revision")?,
                native_room_placement_context: row.try_get("placement_context")?,
            };
            write_loop_ground(tx, authority, item.item_instance_id, &ground).await?;
        }
        // A subsequent push may top up this same stack. Prove this successor
        // while it is still the current version, then restore the usual mode.
        sqlx::query(
            "SET CONSTRAINTS game_monster_item_push_receipt_proven,
             game_item_instance_change_proven, game_item_ground_removal_proven,
             game_item_ground_location_insert_proven IMMEDIATE",
        )
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "SET CONSTRAINTS game_monster_item_push_receipt_proven,
             game_item_instance_change_proven, game_item_ground_removal_proven,
             game_item_ground_location_insert_proven DEFERRED",
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(pushes.len())
}

fn source_addresses(source: &SpellGroundTarget) -> (Vec<Vec<u8>>, Vec<String>) {
    let mut cells = vec![source.spatial_position.clone()];
    let mut maps = vec![source.map_revision.clone()];
    if let Some((cell, map)) = alternate_ground_cell(source) {
        cells.push(cell);
        maps.push(map);
    }
    (cells, maps)
}
