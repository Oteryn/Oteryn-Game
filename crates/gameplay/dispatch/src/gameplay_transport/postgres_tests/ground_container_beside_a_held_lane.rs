//! A bag on the Ground opens while another owner has the spell lane. The session is proven,
//! the bag is found and its contents are read without the write connection.
use super::TestResult;
use super::fixture::Harness;
use super::two_player_world_fixtures::{COIN, run_two_players_with_reads};
use crate::durability::observe_passes;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::container_view::ContainerObservation;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::time::Duration;

const BAG: &str = "oteryn:item.tibia.i2854";

#[test]
fn a_ground_bag_opens_beside_a_held_lane_postgres() -> TestResult {
    run_two_players_with_reads("ground_bag_beside_lane", 1, exercise)
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let actor = player.runtime_actor.ok_or("actor")?;
    // The world has a stack of coins in the backpack. This case needs an empty bag there.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let bag: Vec<u8> = sqlx::query_scalar(
        "UPDATE game_item_instances SET definition_production_key = $1, quantity = 1 \
          WHERE definition_production_key = $2 AND lifecycle = 1 \
          RETURNING uuid_send(item_instance_id)",
    )
    .bind(BAG)
    .bind(COIN)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let bag: [u8; 16] = bag.as_slice().try_into()?;
    let moved = owner
        .move_loop_item(
            actor,
            UseCommand {
                game_session_id: player.game_session_id,
                command_id: 1,
                item_fence: player.item_fence,
            },
            LoopMove {
                item: ItemKey::Instance(bag),
                count: None,
                target: LoopTarget::Ground(WorldTilePosition {
                    x: 7,
                    y: 0,
                    floor: -7,
                }),
                slot: None,
            },
        )
        .await;
    assert_eq!(moved, LoopMoveResult::Committed);
    let _kept = owner.states.loop_ground.keep();
    owner.refresh_ground().await.ok_or("the Ground")?;

    let lane = owner.optional_spell_lane_permit().await.ok_or("the lane")?;
    let (seen, passes) = observe_passes(tokio::time::timeout(
        Duration::from_secs(1),
        owner.observe_container(actor, player.item_fence, ItemKey::Instance(bag)),
    ))
    .await;
    let field = ItemKey::BrowseField {
        x: 7,
        y: 0,
        floor: 7,
    };
    assert!(matches!(
        seen?.ok_or("the view needs the lane")?,
        ContainerObservation::Container { carried: false, parent, entries, .. }
            if parent == Some(field) && entries.is_empty()
    ));
    assert_eq!(passes, 0, "passes of the write connection");
    drop(lane);
    Ok(())
}
