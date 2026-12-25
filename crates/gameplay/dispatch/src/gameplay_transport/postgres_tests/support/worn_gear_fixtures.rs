//! Two helmets in the main backpack, and what the store and memory say of them.
use super::full_world_support::*;
use super::memory_cast_fixtures::{Owner, prove};
use crate::content::native_gameplay::NativeGameplayState;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::hotkey_equip::Request;

pub(super) const STEEL: (u8, &str, i64) = (90, "oteryn:item.tibia.i3351", 20);
pub(super) const BRASS: (u8, &str, i64) = (92, "oteryn:item.tibia.i3354", 30);
pub(super) const HEAD: i16 = 1;

/// Test-only custody: both helmets in the main backpack.
pub(super) async fn seed_helmets(h: &Harness) -> TestResult {
    seed_in_the_backpack(h, &[STEEL, BRASS]).await
}

/// Test-only custody: seed, definition and place in the main backpack of each item.
pub(super) async fn seed_in_the_backpack(h: &Harness, items: &[(u8, &str, i64)]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for &(seed, key, ordinal) in items {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", 1),
        ))
        .execute(&mut *tx)
        .await?;
        let placed = sqlx::query(
            "INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,\
             item_instance_id,placement_ordinal,placed_transaction_id) \
             SELECT character_id,world_id,item_instance_id,encode($2,'hex')::uuid,$3::bigint,\
             encode($2,'hex')::uuid FROM game_item_container_slots \
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .bind(id(seed).as_slice())
        .bind(ordinal)
        .execute(&mut *tx)
        .await?;
        assert_eq!(placed.rows_affected(), 1);
    }
    tx.commit().await?;
    Ok(())
}

/// The hotkey of an item.
pub(super) fn named(
    native: &NativeGameplayState,
    (_, key, _): (u8, &str, i64),
) -> TestResult<Request> {
    let definition = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", key, "definition-r1"))
        .ok_or("item ref")?;
    Ok(Request { definition })
}

/// Where a stored item is, and its state revision. The place is a slot or a backpack ordinal.
#[derive(Debug, PartialEq, sqlx::FromRow)]
pub(super) struct Stored {
    pub(super) slot: Option<i16>,
    pub(super) ordinal: Option<i64>,
    pub(super) state_revision: i64,
}

pub(super) async fn stored(h: &Harness, seed: u8) -> TestResult<Stored> {
    Ok(sqlx::query_as(
        "SELECT s.slot, e.placement_ordinal::bigint AS ordinal, \
                i.state_revision::bigint AS state_revision \
           FROM game_item_instances i \
           LEFT JOIN game_character_equipment_slots s USING (item_instance_id) \
           LEFT JOIN game_item_container_entries e USING (item_instance_id) \
          WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1",
    )
    .bind(id(seed).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// The stored moves of gear and the stored revision of the gear.
pub(super) async fn saved(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_equipment_receipts), revision::bigint \
           FROM game_character_equipment_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// What the player has on the head, with its state revision.
pub(super) async fn on_head(
    owner: &Owner<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
) -> TestResult<Option<([u8; 16], u64)>> {
    let worn = owner
        .worn_equipment(actor, session)
        .await
        .ok_or("worn equipment")?;
    Ok(worn
        .items
        .iter()
        .find(|item| item.slot == 1)
        .map(|item| (item.item_instance_id, item.state_revision)))
}

/// The list is on, and what `session` wears may be kept.
pub(super) async fn remember(owner: &Owner<'_, '_, '_>, session: GameSessionId) -> TestResult {
    owner.open_list(true).await.ok_or("a new list")?;
    prove(owner).await?;
    // The first sight of the session comes before its copies are read, or it drops them.
    let _ = owner.states.owner_copies.note(session);
    prove(owner).await
}

/// One round of the saver while play goes on. A planned stop would close the list for good.
pub(super) async fn save_in_play(owner: &Owner<'_, '_, '_>) -> TestResult {
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let never = CancellationToken::new();
    tokio::select! {
        end = owner.run_list_saver(&never) => Err(format!("the saver ended: {end:?}").into()),
        () = async {
            journal.save_early();
            journal.all_saved().await;
        } => Ok(()),
    }
}
