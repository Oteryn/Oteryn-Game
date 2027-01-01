//! Plan a single whole-stack stow. Never sweep a tile or a corpse.
use super::stow::{StowInput, eligible, plan};
use super::*;

pub(super) async fn ground_plan<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    request: &StashRequest,
    native: &NativeGameplayState,
    content: &C,
    at: &crate::durability::item_loop_move::LoopGround,
) -> Result<Option<Result<Plan, StashOutcome>>, DurabilityError> {
    let Some(source) = request.source.filter(|_| {
        request.row_open
            && request.access_refusal.is_none()
            && matches!(request.intent.action, StashAction::Stow(_))
    }) else {
        return Ok(None);
    };
    let world = fence.runtime_scope.world_id();
    let channel = scope_of(&fence)
        .map_err(|_| DurabilityError::InvalidStoredState)?
        .1;
    // Lock the ground root first, as a simultaneous pickup would, then read
    // the path again after the leaf lock. Reject a changed root or cell.
    let root:Option<Vec<u8>>=sqlx::query_scalar(
      "SELECT uuid_send(i.item_instance_id) FROM game_ground_container_root(encode($1,'hex')::uuid) t
       JOIN game_item_instances i ON i.item_instance_id=t.root WHERE i.lifecycle=1 AND i.world_id=encode($2,'hex')::uuid FOR UPDATE OF i")
       .bind(source.as_slice()).bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(root) = root else {
        return Ok(None);
    };
    sqlx::query("SELECT item_instance_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid FOR UPDATE")
     .bind(source.as_slice()).fetch_optional(&mut **tx).await?;
    let row=sqlx::query(
         "SELECT i.item_instance_id::text AS item, i.definition_family,
          i.definition_production_key AS definition_key,i.definition_revision_ref AS definition_revision,
          i.quantity,to_jsonb(i) AS before_item,t.depth+1 AS depth,
          uuid_send(CASE WHEN t.depth=0 THEN t.root ELSE n.parent_item_instance_id END) AS parent,
          CASE WHEN t.depth=0 THEN g.stack_ordinal::text ELSE n.placement_ordinal::text END AS ordinal,
          to_jsonb(g) AS ground_before,encode($8,'hex') AS actor,
          -- A balance has no owner: a Store or daily reward item stays an item.
               NOT EXISTS(SELECT 1 FROM game_item_bindings WHERE item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_keys WHERE item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_tiers WHERE item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_active_timed_states WHERE item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_texts WHERE item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_imbuements WHERE item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules WHERE item_instance_id=i.item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules WHERE item_instance_id=i.item_instance_id) AS plain
          FROM game_item_instances i CROSS JOIN LATERAL game_ground_container_root(i.item_instance_id) t
          JOIN game_item_ground_locations g ON g.item_instance_id=t.root
          LEFT JOIN game_item_nested_entries n ON n.item_instance_id=i.item_instance_id
          WHERE i.item_instance_id=encode($1,'hex')::uuid AND t.root=encode($2,'hex')::uuid AND i.lifecycle=1
           AND g.world_id=encode($3,'hex')::uuid AND g.scope_kind=1 AND g.channel_id=encode($4,'hex')::uuid
           AND g.runtime_scope_ownership_generation=$5::text::numeric AND g.stack_ordinal IS NOT NULL
           AND g.map_revision=$6 AND g.content_revision=$7 AND g.native_room_placement_context=$9
           AND game_ground_container_reachable(g.spatial_position,$8)
           AND game_item_loop_drop_ref(g.corpse_ref)
           AND NOT EXISTS(SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id=t.root AND m.loot_purpose_key='CORPSE_MATERIALIZATION')")
        .bind(source.as_slice()).bind(&root).bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(&at.map_revision).bind(&at.content_revision)
        .bind(&at.spatial_position).bind(&at.placement_context).fetch_optional(&mut **tx).await?;
    let Some(row) = row else {
        return Ok(Some(Err(StashOutcome::Stale)));
    };
    if !eligible(&row, native, content)? {
        return Ok(Some(Err(StashOutcome::Unsupported)));
    }
    let count = u32::try_from(row.try_get::<i64, _>("quantity")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let parent: Vec<u8> = row.try_get("parent")?;
    let line = json!({"item":row.try_get::<String,_>("item")?,"count":count,"ordinal":row.try_get::<String,_>("ordinal")?,
       "before":row.try_get::<Value,_>("before_item")?,"nested":row.try_get::<i32,_>("depth")?>1,
       "ground":row.try_get::<Value,_>("ground_before")?,"actor":row.try_get::<String,_>("actor")?});
    Ok(Some(
        plan(
            tx,
            fence,
            vec![StowInput {
                definition: definition(&row)?,
                parent,
                line,
                count,
            }],
        )
        .await?,
    ))
}
