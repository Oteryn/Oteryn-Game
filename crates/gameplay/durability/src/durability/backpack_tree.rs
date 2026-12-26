//! The items of a Character's main backpack with every bag inside it, as sources of one item
//! transaction (Crystal 201189f8 player.cpp `getInventoryItemsFromId` and `removeItemOfType`).
//!
//! Only the main backpack is walked. A quiver or another container in an equipment slot is not
//! a source here, and neither are the inboxes.
use super::item_mint::uuid_text;
use super::{DurabilityError, character_progression::numeric_u64};
use crate::domain::CharacterId;
use crate::foundation::WorldId;
use sqlx::Row;

/// The walk stops here and refuses. The item loop keeps a carried tree at 500 items.
const WALK_ROWS_MAX: usize = 510;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TreeEntry {
    pub(super) item: [u8; 16],
    /// The bag that holds the item, or `None` for a direct entry of the backpack.
    pub(super) bag: Option<[u8; 16]>,
    pub(super) ordinal: u64,
}

/// Every item of the backpack tree in display order: an entry is followed by the entries below
/// it, and a bag stands at its own place with its contents. All item rows are locked in the
/// order of their ids. `None` when the tree is larger than the walk.
pub(super) async fn lock(
    connection: &mut sqlx::PgConnection,
    character: CharacterId,
    world: WorldId,
) -> std::result::Result<Option<Vec<TreeEntry>>, DurabilityError> {
    let rows = sqlx::query(
        "WITH RECURSIVE carried AS (
           SELECT e.item_instance_id,NULL::uuid AS bag,e.placement_ordinal,1 AS depth,
                  ARRAY[e.placement_ordinal]::numeric[] AS path
             FROM game_item_container_slots s
             JOIN game_item_container_entries e ON e.parent_item_instance_id=s.item_instance_id
                                               AND e.character_id=s.character_id
            WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
              AND e.world_id=s.world_id
           UNION ALL
           SELECT n.item_instance_id,n.parent_item_instance_id,n.placement_ordinal,c.depth+1,
                  c.path||n.placement_ordinal
             FROM carried c JOIN game_item_nested_entries n
               ON n.parent_item_instance_id=c.item_instance_id
              AND n.world_id=encode($2,'hex')::uuid
            WHERE c.depth<8
         ), bounded AS MATERIALIZED (
           SELECT * FROM carried LIMIT $3
         ), locked AS MATERIALIZED (
           SELECT i.item_instance_id FROM game_item_instances i JOIN bounded USING(item_instance_id)
            ORDER BY i.item_instance_id FOR UPDATE OF i
         )
         SELECT c.item_instance_id::text,c.bag::text,c.placement_ordinal::text
           FROM bounded c JOIN locked USING(item_instance_id) ORDER BY c.path DESC",
    )
    .bind(character.as_bytes().as_slice())
    .bind(world.as_bytes().as_slice())
    .bind(i64::try_from(WALK_ROWS_MAX).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(connection)
    .await?;
    if rows.len() >= WALK_ROWS_MAX {
        return Ok(None);
    }
    rows.iter()
        .map(|row| {
            Ok(TreeEntry {
                item: uuid_text(&row.try_get::<String, _>("item_instance_id")?)?,
                bag: row
                    .try_get::<Option<String>, _>("bag")?
                    .map(|bag| uuid_text(&bag))
                    .transpose()?,
                ordinal: numeric_u64(row, "placement_ordinal")?,
            })
        })
        .collect::<std::result::Result<Vec<_>, DurabilityError>>()
        .map(Some)
}

/// Removes the entry of an item burned whole out of a bag. The entry must still be the planned
/// one.
pub(super) async fn remove_from_bag(
    connection: &mut sqlx::PgConnection,
    item: &[u8],
    bag: &[u8],
    ordinal: u64,
) -> std::result::Result<(), DurabilityError> {
    let removed = sqlx::query(
        "DELETE FROM game_item_nested_entries
          WHERE item_instance_id=encode($1,'hex')::uuid
            AND parent_item_instance_id=encode($2,'hex')::uuid
            AND placement_ordinal=$3::text::numeric(20,0)",
    )
    .bind(item)
    .bind(bag)
    .bind(ordinal.to_string())
    .execute(connection)
    .await?;
    if removed.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}
