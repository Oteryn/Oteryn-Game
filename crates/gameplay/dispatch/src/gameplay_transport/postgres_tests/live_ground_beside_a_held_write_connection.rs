//! A live map poll shows what memory has, also while another owner has the write connection. What
//! only the stored rows know reaches it through the background read, on a read connection.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::two_player_world_fixtures::{COIN, STACK, run_two_players_with_reads};
use super::unsaved_play_fixtures::assert_custody;
use crate::durability::observe_passes;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView};
use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
use crate::map::overlay::TilePos;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::time::Duration;

/// The tile beside the player, with the floor as the map counts it.
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 7,
    y: 0,
    floor: -7,
};
const BESIDE: TilePos = TilePos {
    x: 7,
    y: 0,
    floor: -7,
};
/// Where another writer puts the stack: below the player.
const BELOW: TilePos = TilePos {
    x: 6,
    y: 0,
    floor: -7,
};
/// A poll that waited for the write connection would take longer.
const ONE_POLL: Duration = Duration::from_secs(1);

#[test]
fn a_live_map_shows_memory_and_the_background_read_beside_a_held_writer_postgres() -> TestResult {
    run_two_players_with_reads("live_ground_beside_writes", 1, exercise)
}

/// One live poll. True when it has something new for the client.
async fn poll(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: AdmittedSession,
    view: &mut SessionMapView,
    items: &mut SessionItemView,
) -> TestResult<bool> {
    let actor = player.runtime_actor.ok_or("actor")?;
    let (update, passes) = observe_passes(tokio::time::timeout(
        ONE_POLL,
        owner.observe_world_map(actor, view, items),
    ))
    .await;
    assert_eq!(passes, 0, "a live poll asks the database nothing");
    match update?.ok_or("the live map ended")?.map_err(debug)? {
        None => Ok(false),
        Some(MapUpdate::Delta(_)) => Ok(true),
        Some(MapUpdate::Snapshot(_)) => Err("a live map began again".into()),
    }
}

/// Where the picture that polls share shows `item`.
async fn lies(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    item: [u8; 16],
) -> TestResult<Option<TilePos>> {
    let base = owner
        .bundle_map()
        .ok_or("bundle map")?
        .overlay
        .base()
        .clone();
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let ground =
        crate::gameplay_transport::loop_move::live_ground::live_ground(owner, &base, index)
            .await
            .ok_or("the Ground")?;
    Ok(ground.ground_entry(&item).map(|(at, _)| at))
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let fence = player.item_fence.ok_or("item fence")?;
    let actor = player.runtime_actor.ok_or("actor")?;
    let command = |command_id| UseCommand {
        game_session_id: player.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let (coins, quantity): (Vec<u8>, i64) = sqlx::query_as(
        "SELECT uuid_send(item_instance_id), quantity FROM game_item_instances \
          WHERE definition_production_key = $1 AND lifecycle = 1",
    )
    .bind(COIN)
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(quantity, i64::from(STACK));
    let item: [u8; 16] = coins.as_slice().try_into()?;
    let step = |target| LoopMove {
        item: ItemKey::Instance(item),
        count: None,
        target,
        slot: None,
    };
    let drop_it = step(LoopTarget::Ground(FIELD));
    let pick_up = step(LoopTarget::MainBackpack);

    let mut view = SessionMapView::default();
    let mut items = SessionItemView::resume(Default::default()).with_map_view();
    let first = owner
        .observe_world_map(actor, &mut view, &mut items)
        .await
        .ok_or("the first map")?
        .map_err(debug)?;
    assert!(matches!(first, Some(MapUpdate::Snapshot(_))));
    let _kept = owner.states.loop_ground.keep();
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    let dropped = owner
        .move_carried_from_memory(actor, command(1), drop_it)
        .await;
    assert_eq!(dropped, Some(LoopMoveResult::Committed));

    // The write connection is away. The drop and the pickup are in memory only.
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    assert!(
        poll(owner, player, &mut view, &mut items).await?,
        "the drop"
    );
    assert_eq!(lies(owner, item).await?, Some(BESIDE));
    assert!(!poll(owner, player, &mut view, &mut items).await?, "again");
    let picked = owner
        .move_carried_from_memory(actor, command(2), pick_up)
        .await;
    assert_eq!(picked, Some(LoopMoveResult::Committed));
    assert!(
        poll(owner, player, &mut view, &mut items).await?,
        "the pickup"
    );
    assert_eq!(lies(owner, item).await?, None);
    drop(held);

    // The stack is dropped again and saved. The list no longer has it, and the picture was not
    // read again: the stack does not disappear between the two.
    let dropped = owner
        .move_carried_from_memory(actor, command(3), drop_it)
        .await;
    assert_eq!(dropped, Some(LoopMoveResult::Committed));
    assert!(
        poll(owner, player, &mut view, &mut items).await?,
        "the second drop"
    );
    let stop = CancellationToken::new();
    let (end, released) = tokio::join!(owner.run_list_saver(&stop), async {
        let left = owner.leave_list([fence], Duration::from_secs(20)).await;
        let released = left.is_some();
        drop(left);
        stop.cancel();
        released
    });
    assert!(released, "the moves are saved");
    assert_eq!(end, RunEnd::Saved);
    assert_custody(&harness.pool).await?;
    assert_eq!(lies(owner, item).await?, Some(BESIDE));
    assert!(!poll(owner, player, &mut view, &mut items).await?, "saved");

    // A committed writer moves the stack, as a wall that is cast is known to the rows alone.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let moved = sqlx::query(
        "UPDATE game_item_ground_locations \
            SET spatial_position = overlay(spatial_position placing decode('00000006','hex') from 1 for 4) \
          WHERE item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(moved.rows_affected(), 1);
    tx.commit().await?;
    owner.states.loop_ground.invalidate();

    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    assert!(
        !poll(owner, player, &mut view, &mut items).await?,
        "a poll keeps the picture until the background has read the rows"
    );
    tokio::time::timeout(ONE_POLL, owner.refresh_ground())
        .await?
        .ok_or("the background read needs the write connection")?;
    assert!(
        poll(owner, player, &mut view, &mut items).await?,
        "the move"
    );
    assert_eq!(lies(owner, item).await?, Some(BELOW), "shown once, there");
    // The inventory after a committed change: the stack is no longer carried.
    let carried = tokio::time::timeout(
        ONE_POLL,
        owner.observe_character_inventory(actor, player.game_session_id),
    )
    .await?
    .ok_or("the inventory needs the write connection")?;
    assert!(
        carried
            .entries
            .iter()
            .all(|entry| entry.key != ItemKey::Instance(item))
    );
    drop(held);
    Ok(())
}
