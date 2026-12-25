//! A stack that is dropped and picked up again before anything is saved. Everybody sees the Ground
//! as memory has it, and the save leaves the same stack with the same id in the backpack.
use super::TestResult;
use super::fixture::Harness;
use super::two_player_world_fixtures::{COIN, STACK, run_two_players};
use super::unsaved_play_fixtures::assert_custody;
use crate::durability::observe_passes;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{AdmittedSession, UseCommand};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::loop_move::loop_ground;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::time::Duration;

/// The tile beside the player, with the floor as the map counts it.
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 7,
    y: 0,
    floor: -7,
};

#[test]
fn a_dropped_stack_is_picked_up_from_memory_and_saved_once_postgres() -> TestResult {
    run_two_players("pickup_from_memory", exercise)
}

/// The stack as the stored rows have it: its id, its quantity, and whether it is carried.
async fn stored(harness: &Harness) -> TestResult<Vec<(Vec<u8>, i64, bool)>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), i.quantity, e.item_instance_id IS NOT NULL \
           FROM game_item_instances i \
           LEFT JOIN game_item_container_entries e USING (item_instance_id) \
          WHERE i.definition_production_key = $1 AND i.lifecycle = 1",
    )
    .bind(COIN)
    .fetch_all(&harness.pool)
    .await?)
}

/// The stored moves.
async fn receipts(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
            .fetch_one(&harness.pool)
            .await?,
    )
}

/// Whether the Ground shows `item`.
async fn lies(owner: &ComposedFreshAdmission<'_, '_, '_>, item: [u8; 16]) -> TestResult<bool> {
    let base = owner
        .bundle_map()
        .ok_or("bundle map")?
        .overlay
        .base()
        .clone();
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index());
    let ground = loop_ground(owner, &base, index.map(|index| &**index))
        .await
        .ok_or("the Ground")?;
    Ok(ground.ground_entry(&item).is_some())
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [admitted, _]: [AdmittedSession; 2],
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let before = stored(harness).await?;
    let [(coins, quantity, true)] = before.as_slice() else {
        return Err("one carried stack".into());
    };
    assert_eq!(*quantity, i64::from(STACK));
    let item: [u8; 16] = coins.as_slice().try_into()?;
    let step = |target| LoopMove {
        item: ItemKey::Instance(item),
        count: None,
        target,
        slot: None,
    };
    let drop_it = step(LoopTarget::Ground(FIELD));
    let pick_up = step(LoopTarget::MainBackpack);
    // Without a list every move belongs to its transaction.
    assert_eq!(
        owner
            .move_carried_from_memory(actor, command(1), drop_it)
            .await,
        None
    );

    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    assert!(!lies(owner, item).await?);
    assert_eq!(
        owner
            .move_carried_from_memory(actor, command(1), drop_it)
            .await,
        Some(LoopMoveResult::Committed)
    );
    assert!(lies(owner, item).await?, "everybody sees the drop");
    let (picked, passes) =
        observe_passes(owner.move_carried_from_memory(actor, command(2), pick_up)).await;
    assert_eq!(picked, Some(LoopMoveResult::Committed));
    assert_eq!(passes, 0, "the pickup asks the database nothing");
    assert!(!lies(owner, item).await?, "nobody sees it any more");
    // The answer was lost and the command comes again.
    assert_eq!(
        owner
            .move_carried_from_memory(actor, command(2), pick_up)
            .await,
        Some(LoopMoveResult::Committed)
    );
    let carried = journal
        .carried(crate::durability::channel_batch::SaveSession::of(&fence))
        .ok_or("memory knows the items")?;
    let entries = &carried.backpack.as_ref().ok_or("backpack")?.entries;
    assert_eq!(entries.len(), 1);
    assert!(entries.iter().all(
        |entry| entry.item.item_instance_id == item && entry.item.quantity == u32::from(STACK)
    ));
    assert_eq!(receipts(harness).await?, 0);
    assert_eq!(
        stored(harness).await?,
        before,
        "a process that ends now loses both"
    );

    let stop = CancellationToken::new();
    let (end, released) = tokio::join!(owner.run_list_saver(&stop), async {
        let left = owner.leave_list([fence], Duration::from_secs(20)).await;
        let released = left.is_some();
        drop(left);
        stop.cancel();
        released
    });
    assert!(released, "both moves are saved");
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(receipts(harness).await?, 2);
    assert_eq!(stored(harness).await?, before, "the same stack, once");
    let ground: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(ground, 0);
    assert!(!lies(owner, item).await?);
    assert_custody(&harness.pool).await
}
