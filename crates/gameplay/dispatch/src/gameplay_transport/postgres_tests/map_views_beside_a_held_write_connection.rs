//! A container of the map and Browse Field are answered while other owners have the write
//! connection and the spell lane: from the picture of the live map, with the session proven by a
//! read connection or by memory.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::two_player_world_fixtures::{COIN, run_two_players_with_reads};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::container_view::ContainerObservation;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::time::Duration;

/// A view that waited for the write connection would take longer.
const ONE_VIEW: Duration = Duration::from_secs(1);

#[test]
fn map_container_and_browse_field_open_beside_a_held_writer_postgres() -> TestResult {
    run_two_players_with_reads("map_views_beside_writes", 1, exercise)
}

async fn view(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: AdmittedSession,
    key: ItemKey,
) -> TestResult<ContainerObservation> {
    let actor = player.runtime_actor.ok_or("actor")?;
    let seen = tokio::time::timeout(
        ONE_VIEW,
        owner.observe_container(actor, player.item_fence, key),
    )
    .await?;
    Ok(seen.ok_or("the view needs the write connection or the lane")?)
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let fence = player.item_fence.ok_or("item fence")?;
    let actor = player.runtime_actor.ok_or("actor")?;
    let map = owner.bundle_map().ok_or("bundle map")?;
    let bag = ItemKey::MapBase {
        bundle_digest: map.overlay.base().digest(),
        placement_key: crate::map::view::placement_key(
            TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
            1,
        )
        .ok_or("the bag of the map")?,
        reset_epoch: owner.reset_epoch,
    };
    let field = ItemKey::BrowseField {
        x: 7,
        y: 0,
        floor: 7,
    };
    let coins: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances \
          WHERE definition_production_key = $1 AND lifecycle = 1",
    )
    .bind(COIN)
    .fetch_one(&harness.pool)
    .await?;
    let coins: [u8; 16] = coins.as_slice().try_into()?;

    let _kept = owner.states.loop_ground.keep();
    owner.refresh_ground().await.ok_or("the first Ground")?;
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    let dropped = owner
        .move_carried_from_memory(
            actor,
            UseCommand {
                game_session_id: player.game_session_id,
                command_id: 1,
                item_fence: Some(fence),
            },
            LoopMove {
                item: ItemKey::Instance(coins),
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
    assert_eq!(dropped, Some(LoopMoveResult::Committed));

    let lane = owner.optional_spell_lane_permit().await.ok_or("the lane")?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    // First a read connection proves the session, then memory does.
    for remembered in [false, true] {
        if remembered {
            let (scope, generation) = {
                let runtime = owner.runtime.lock().await;
                let binding = runtime.binding();
                (binding.runtime_scope(), binding.scope_generation())
            };
            assert!(!owner.prove_owner(scope, generation).await.map_err(debug)?);
            owner.refresh_ordinary().await.map_err(debug)?;
            assert!(owner.states.owner_copies.ordinary(&fence));
        }
        assert!(matches!(
            view(owner, player, bag).await?,
            ContainerObservation::Container { carried: false, entries, .. } if entries.is_empty()
        ));
        let ContainerObservation::BrowseField { entries, .. } = view(owner, player, field).await?
        else {
            return Err("the field beside the player opens".into());
        };
        assert!(
            entries
                .iter()
                .any(|entry| entry.key == ItemKey::Instance(coins)),
            "the drop that is only in memory"
        );
    }

    // The rules stay: a field out of reach, and a connection that was replaced.
    let far = ItemKey::BrowseField {
        x: 9,
        y: 0,
        floor: 7,
    };
    assert_eq!(
        view(owner, player, far).await?,
        ContainerObservation::TooFar
    );
    let mut replaced = player;
    let mut old = fence;
    old.connection_generation = crate::foundation::ConnectionGeneration::new(
        fence.connection_generation.get().saturating_add(1),
    )
    .map_err(debug)?;
    replaced.item_fence = Some(old);
    for key in [bag, field] {
        assert_eq!(
            view(owner, replaced, key).await?,
            ContainerObservation::Gone
        );
    }
    drop(held);
    drop(lane);
    Ok(())
}
