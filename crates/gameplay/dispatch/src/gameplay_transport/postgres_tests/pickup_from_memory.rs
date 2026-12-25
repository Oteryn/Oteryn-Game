//! A stack that is dropped and picked up again before anything is saved. Everybody sees the Ground
//! as memory has it, and the save leaves the same stack with the same id in the backpack.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::durability::observe_passes;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::loop_move::loop_ground;
use crate::map::boot::{BootPins, boot, native_item_definition};
use crate::map::overlay::TilePos;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::time::Duration;

const BAG: &str = "oteryn:item.tibia.i2854";
const COIN: &str = "oteryn:item.tibia.i3031";
const STACK: u8 = 7;
/// The tile beside the player, with the floor as the map counts it.
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 7,
    y: 0,
    floor: -7,
};

#[test]
fn a_dropped_stack_is_picked_up_from_memory_and_saved_once_postgres() -> TestResult {
    let name = "a_dropped_stack_is_picked_up_from_memory_and_saved_once_postgres";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|err| err.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "pickup_from_memory", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        deps.room = pin.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (BAG, reference(BAG).ok_or("bag ref")?.get() - 1),
            (COIN, reference(COIN).ok_or("coin ref")?.get() - 1),
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        let sector = bundle.sectors.first_mut().ok_or("sector")?;
        let tile = sector
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 7)
            .ok_or("field")?;
        tile.items.truncate(1);
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| native_item_definition(Some(native), key),
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let combat_room = deps
            .room
            .bundle_view(
                cells.clone(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .ok_or("browse combat room")?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            (6, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        item_look_fixtures::seed_main_backpack(&harness, &[(COIN, i64::from(STACK))]).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        let result = exercise(&owner, &harness, admitted).await;
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    })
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
    admitted: crate::gameplay_transport::connection::AdmittedSession,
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
    Ok(())
}
