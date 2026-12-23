//! A cold map projection must yield the Channel lane before queuing for Ground.
use super::fixture::{Harness, debug};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, HOLDER_TICKET_REGISTERED,
    connection::FreshAdmissionAuthority,
    item_view::SessionItemView,
    world_map::{MapUpdate, SessionMapView},
};
use std::sync::Arc;
use std::task::Poll;
use tokio::sync::Notify;

#[test]
fn ground_map_poll_releases_channel_lane_before_waiting_for_holder() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("ground-map-holder-fifo", move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(scenario(admin, false))
    })
}

#[test]
fn m06_holder_fifo_initial_map_snapshot_outlasts_command_window() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("initial-map-holder-fifo", move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(scenario(admin, true))
    })
}

async fn scenario(admin: String, outlast_command_window: bool) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "ground_map_holder_fifo", true, false).await?;
    let result = observe_during_holder_checkout(&harness, outlast_command_window).await;
    let cleanup = harness.cleanup().await;
    result?;
    cleanup
}

async fn observe_during_holder_checkout(
    harness: &Harness,
    outlast_command_window: bool,
) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fixture::fence(1)?.runtime_scope.world_id();
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let active = controller.active().ok_or("active generation")?;
    let world = crate::map::boot::tests::door_world()?;
    let start = world.start();
    let at = MovementLocalPosition {
        x: i32::from(start.x),
        y: i32::from(start.y),
        floor: -i16::from(start.floor),
    };
    let room = activated.qualified_room();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activated.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, at)
        .map_err(debug)?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();

    // No SQL work runs on this holder. Keep the connection itself checked out
    // so the contention can outlast a semantic pass without retiring it.
    let mut holder = tokio::time::timeout(COMMAND_HOLDER_WINDOW, async {
        owner.root.await_ready().await?;
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready())
    })
    .await??;
    let mut view = SessionMapView::default();
    let mut items = SessionItemView::resume(Default::default()).with_map_view();
    let registered = Arc::new(Notify::new());
    // Boxed, so that the completed observation gives `view` back for the live poll below.
    let mut update = Box::pin(DurabilityRoot::with_holder_owner(
        HOLDER_TICKET_REGISTERED.scope(
            Arc::clone(&registered),
            owner.observe_world_map(deps.actor, &mut view, &mut items),
        ),
    ));
    let first = std::future::poll_fn(|cx| Poll::Ready(update.as_mut().poll(cx))).await;
    assert!(
        first.is_pending(),
        "a cold Ground view needs the checked-out holder, got {first:?}"
    );
    let lane = owner
        .spell_lane
        .try_acquire()
        .ok_or("map poll waited for Ground while holding the Channel lane")?;
    drop(lane);
    tokio::time::timeout(COMMAND_HOLDER_WINDOW, registered.notified()).await?;
    if outlast_command_window {
        // An initial snapshot is never deferred as "unchanged": it keeps its place in
        // the holder FIFO past one command window instead of ending the admission.
        assert!(
            tokio::time::timeout(2 * COMMAND_HOLDER_WINDOW, &mut update)
                .await
                .is_err(),
            "the initial map snapshot gave up after one command window"
        );
    }

    let returned = holder
        .return_to_pool_observed_until(std::time::Instant::now() + COMMAND_HOLDER_WINDOW)
        .await;
    assert!(matches!(
        returned,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    ));
    let observed = tokio::time::timeout(COMMAND_HOLDER_WINDOW, update)
        .await?
        .ok_or("map observer became unavailable")?
        .map_err(debug)?;
    let Some(MapUpdate::Snapshot(snapshot)) = observed else {
        return Err("the map snapshot did not arrive after the Ground holder returned".into());
    };
    let decoded = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
        .map_err(debug)?;
    assert!(decoded.tiles.iter().any(|tile| tile.position.x == at.x
        && tile.position.y == at.y
        && tile.position.floor == at.floor));

    // A live poll that meets a busy lane keeps its sent cursors: the next refresh asks again.
    let lane = owner
        .spell_lane
        .try_acquire()
        .ok_or("the Channel lane is free after the snapshot")?;
    let busy = DurabilityRoot::with_holder_owner(crate::durability::with_holder_deadline(
        tokio::time::Instant::now(),
        owner.observe_world_map(deps.actor, &mut view, &mut items),
    ))
    .await;
    drop(lane);
    assert!(
        matches!(busy, Some(Ok(None))),
        "a busy lane ended the live map view, got {busy:?}"
    );
    eprintln!("GROUND_MAP_HOLDER_FIFO_EXECUTED");
    Ok(())
}
