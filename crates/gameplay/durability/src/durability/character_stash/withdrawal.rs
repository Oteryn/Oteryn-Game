//! Reserve a complete withdrawal before minting any items.
use super::*;
use std::collections::BTreeMap;

pub(super) const CHUNK_SIZE: u32 = 20;
type Destination = (Vec<u8>, u64);
type Occupancy = BTreeMap<Vec<u8>, (usize, u64)>;

fn allocate(
    bags: Vec<(Vec<u8>, usize)>,
    used: Occupancy,
    required: usize,
) -> Option<Vec<Destination>> {
    let mut result = Vec::with_capacity(required);
    for (bag, capacity) in bags {
        let (count, highest) = used.get(&bag).copied().unwrap_or_default();
        let take = capacity.saturating_sub(count).min(required - result.len());
        for index in 1..=take {
            result.push((bag.clone(), highest.checked_add(index as u64)?));
        }
        if result.len() == required {
            return Some(result);
        }
    }
    None
}

pub(super) async fn slots<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    root: &[u8],
    world: &[u8],
    capacity: usize,
    required: usize,
    content: &C,
) -> Result<Option<Vec<Destination>>, DurabilityError> {
    // The character fence and backpack lock serialize the graph.
    let rows=sqlx::query("WITH RECURSIVE tree AS (
        SELECT item_instance_id,parent_item_instance_id,placement_ordinal,1 AS depth FROM game_item_container_entries
        WHERE parent_item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
        UNION ALL
        SELECT n.item_instance_id,n.parent_item_instance_id,n.placement_ordinal,t.depth+1
        FROM tree t JOIN game_item_nested_entries n ON n.parent_item_instance_id=t.item_instance_id
        WHERE t.depth<8 AND n.world_id=encode($2,'hex')::uuid
    ), bounded AS MATERIALIZED(SELECT * FROM tree LIMIT 501)
    SELECT uuid_send(t.item_instance_id) AS item,uuid_send(t.parent_item_instance_id) AS parent,
           t.placement_ordinal::text AS ordinal,t.depth,i.definition_production_key AS definition_key,
           i.definition_revision_ref AS definition_revision,i.lifecycle=1 AND i.world_id=encode($2,'hex')::uuid AS live
    FROM bounded t JOIN game_item_instances i USING(item_instance_id)
    ORDER BY t.depth,t.placement_ordinal,t.item_instance_id").bind(root).bind(world).fetch_all(&mut **tx).await?;
    if rows.len() + required > MAX_STASH_OUTPUTS as usize {
        return Ok(None);
    }
    let mut bags = vec![(root.to_vec(), capacity)];
    let mut used = Occupancy::new();
    for row in rows {
        if !row.try_get::<bool, _>("live")? {
            return Err(DurabilityError::InvalidStoredState);
        }
        let ordinal = row
            .try_get::<String, _>("ordinal")?
            .parse::<u64>()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let slot = used.entry(row.try_get("parent")?).or_default();
        slot.0 += 1;
        slot.1 = slot.1.max(ordinal);
        let def = definition(&row)?;
        if row.try_get::<i32, _>("depth")? < 8
            && !content.is_quiver(&def)
            && def.production_key != super::super::item_loop_move::CUSTODY_ITEMS.pouch
            && let Some(cap) = content.loop_facts(&def).and_then(|f| f.container_capacity)
        {
            bags.push((row.try_get("item")?, cap.min(20) as usize));
        }
    }
    Ok(allocate(bags, used, required))
}

pub(super) async fn commit(
    tx: &mut Transaction<'_, Postgres>,
    writer: &StashWriter<'_>,
    plan: Plan,
) -> Result<StashReceipt, DurabilityError> {
    let mut before = plan.before;
    let mut previous = plan.previous;
    let mut primary = None;
    for (batch, lines) in plan.lines.chunks(CHUNK_SIZE as usize).enumerate() {
        let amount = lines
            .iter()
            .try_fold(0u32, |sum, line| {
                sum.checked_add(u32::try_from(line["count"].as_u64()?).ok()?)
            })
            .ok_or(DurabilityError::InvalidStoredState)?;
        let entry = if batch == 0 {
            plan.entry.clone()
        } else {
            // Validate the previous balance head before advancing it, without committing.
            sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
                .execute(&mut **tx)
                .await?;
            sqlx::query("SET CONSTRAINTS ALL DEFERRED")
                .execute(&mut **tx)
                .await?;
            sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
                .fetch_one(&mut **tx)
                .await?
        };
        let chunk = Plan {
            definition: plan.definition.clone(),
            amount,
            entry: entry.clone(),
            before,
            previous,
            parent: plan.parent.clone(),
            lines: lines.to_vec(),
        };
        let receipt = writer
            .write_chunk(
                tx,
                Ok(chunk),
                i16::try_from(batch).map_err(|_| DurabilityError::InvalidStoredState)?,
                0,
            )
            .await?;
        primary.get_or_insert(receipt);
        before -= i64::from(amount);
        previous = Some(entry);
    }
    if before < 0 || before != plan.before - i64::from(plan.amount) {
        return Err(DurabilityError::InvalidStoredState);
    }
    primary.ok_or(DurabilityError::InvalidStoredState)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fills_root_then_nested_bag_and_never_partially_fills() {
        let bags = vec![(vec![1], 20), (vec![2], 20)];
        let used = Occupancy::from([(vec![1], (1, 9)), (vec![2], (2, 5))]);
        let slots = allocate(bags.clone(), used.clone(), 37).unwrap_or_default();
        assert_eq!(slots.len(), 37);
        assert_eq!(slots[18], (vec![1], 28));
        assert_eq!(slots[19], (vec![2], 6));
        assert_eq!(slots[36], (vec![2], 23));
        assert!(allocate(bags, used, 38).is_none());
    }
    #[test]
    fn rejects_ordinal_overflow_before_minting() {
        assert!(
            allocate(
                vec![(vec![1], 20)],
                Occupancy::from([(vec![1], (1, u64::MAX))]),
                1
            )
            .is_none()
        );
    }
}
