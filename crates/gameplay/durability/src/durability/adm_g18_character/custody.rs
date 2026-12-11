use super::{
    CharacterAuthorityError, CharacterId, DurabilityError, Postgres, Transaction, WorldId,
};
use crate::durability::character_authority::uuid_string;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MAX_ITEMS: usize = 4096;

/// Read the same Character-owned custody graph as the retained logout journal.
/// Lock its source relations while taking an offline cut, including the item
/// identities and pinned definitions. A remint would separately need proof of
/// the historical item's complete lineage from the item authority.
pub(super) async fn read(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: WorldId,
) -> Result<[u8; 32], CharacterAuthorityError> {
    sqlx::query(
        "LOCK TABLE game_character_equipment_slots, game_item_container_slots,
                    game_item_character_depot_locations, game_item_character_inbox_locations,
                    game_item_container_entries, game_item_nested_entries, game_item_instances
         IN SHARE MODE NOWAIT",
    )
    .execute(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;
    let character_id = uuid_string(character.as_bytes());
    let world_id = uuid_string(world.as_bytes());
    let unsupported: bool = sqlx::query_scalar(
        "SELECT game_journal_unknown_house($1::text::uuid) OR EXISTS (
           SELECT FROM game_character_equipment_slots WHERE character_id=$1::text::uuid AND world_id<>$2::text::uuid
           UNION ALL SELECT FROM game_item_container_slots WHERE character_id=$1::text::uuid AND world_id<>$2::text::uuid
           UNION ALL SELECT FROM game_item_character_depot_locations WHERE character_id=$1::text::uuid AND world_id<>$2::text::uuid
           UNION ALL SELECT FROM game_item_character_inbox_locations WHERE character_id=$1::text::uuid AND world_id<>$2::text::uuid
           UNION ALL SELECT FROM game_item_container_entries WHERE character_id=$1::text::uuid AND world_id<>$2::text::uuid
         )",
    )
    .bind(&character_id)
    .bind(&world_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;
    if unsupported {
        return Err(CharacterAuthorityError::Rejected);
    }

    let rows = sqlx::query_as(concat!(
        "SELECT item_instance_id, item_world_id, depth, cycle, lifecycle, quantity, to_jsonb(items)::text
         FROM (",
        include_str!("../journal/snapshot.sql"),
        ") items LIMIT $3",
    ))
    .bind(character_id)
    .bind(&world_id)
    .bind(MAX_ITEMS as i64 + 1)
    .fetch_all(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;
    digest(&world_id, rows)
}

type CustodyRow = (String, String, i32, bool, i16, i64, String);

fn digest(world: &str, rows: Vec<CustodyRow>) -> Result<[u8; 32], CharacterAuthorityError> {
    if rows.len() > MAX_ITEMS {
        return Err(CharacterAuthorityError::Rejected);
    }
    let mut ordered = BTreeMap::new();
    for (id, item_world, depth, cycle, lifecycle, quantity, record) in rows {
        if item_world != world
            || !(1..=32).contains(&depth)
            || cycle
            || lifecycle != 1
            || quantity <= 0
            || ordered.insert(id, record).is_some()
        {
            return Err(CharacterAuthorityError::Rejected);
        }
    }
    let mut digest = Sha256::new();
    digest.update(b"oteryn.adm-g18.character-custody.v1\n");
    for record in ordered.into_values() {
        digest.update(record.as_bytes());
        digest.update(b"\n");
    }
    Ok(digest.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_g18_character_custody_digest_refuses_duplicate_or_cyclic_locations()
    -> Result<(), Box<dyn std::error::Error>> {
        let row = |id: &str, body: &str| (id.into(), "world".into(), 1, false, 1, 1, body.into());
        let a = row("instance-1", r#"{"root":"INBOX"}"#);
        let b = row("instance-2", r#"{"root":"DEPOT"}"#);
        let check = |rows| digest("world", rows).map_err(|error| format!("{error:?}"));
        assert_eq!(
            check(vec![a.clone(), b.clone()])?,
            check(vec![b.clone(), a.clone()])?
        );
        assert_ne!(check(vec![a.clone(), b])?, check(vec![a.clone()])?);
        assert!(check(vec![a.clone(), a.clone()]).is_err());
        let mut cycle = a;
        cycle.3 = true;
        assert!(check(vec![cycle]).is_err());
        Ok(())
    }
}
