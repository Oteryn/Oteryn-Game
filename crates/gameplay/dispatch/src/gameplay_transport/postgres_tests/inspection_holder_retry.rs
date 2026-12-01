//! Inspection with an occupied durability holder in a Channel and in an Instance.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id, run},
    item_look_fixtures,
};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::{
    DurabilityError,
    fresh_admission::FreshAdmissionStore,
    item_loop_move::{ItemLoopContent, LoopDestination, LoopGround, LoopMoveRequest},
    item_mint::TypedDefinitionRef,
    item_transfer::{ItemDefinitionFacts, ItemWeightLookup, ItemWeightRefused},
    spell_owner_commit::SpellLane,
};
use crate::foundation::{ChannelRuntimeV1, CharacterId, CharacterLease, CommandId, CommandRef};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    inspection::PAUSE_ITEM_LOOKUP,
    item_ref_admission::{NativeItemWeights, definition_ref},
    item_view::{SessionItemView, inventory_from_backpack},
};
use oteryn_protocol_oteryn::{inspection::Request, item_view::decode_character_inventory};
use std::{
    cell::Cell,
    future::{Future, poll_fn},
    sync::Arc,
    task::Poll,
    time::Duration,
};
use tokio::sync::{Mutex, Notify};

#[test]
fn inspection_instance_postgres_retries_during_item_move() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    item_look_fixtures::large_stack(|| {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "inspection_move_retry", true, false)
                    .await?;
            let result = scenario(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

#[test]
fn channel_carried_and_equipped_inspections_wait_in_fifo_order_postgres() -> TestResult {
    item_look_fixtures::large_stack(item_look_fixtures::scenario_inspection_overlap)
}

pub(super) async fn channel_overlap(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::item_view::{ItemKey, ViewItem};
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    use std::num::NonZeroU32;

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    let equipped = sqlx::query("WITH item AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING character_id,world_id,item_instance_id,placed_transaction_id) INSERT INTO game_character_equipment_slots(character_id,world_id,item_instance_id,placed_transaction_id,slot) SELECT character_id,world_id,item_instance_id,placed_transaction_id,4 FROM item")
        .bind(id(71).as_slice()).execute(&mut *tx).await?;
    assert_eq!(equipped.rows_affected(), 1);
    tx.commit().await?;

    let fence = admitted.item_fence.ok_or("inspection item fence")?;
    let backpack = h.root.read_character_backpack(owner.character, fence.character_id).await?;
    let content = owner.runtime.lock().await.content_pin().server_artifact_digest();
    let equipment = h.root.read_movement_equipment(owner.character, owner.holder, &fence, content).await.map_err(debug)?;
    let item = equipment.equipment().items.first().ok_or("equipped inspection item")?;
    let mut inventory = inventory_from_backpack(backpack.as_ref(), |item| definition_ref(index, item))
        .ok_or("inspection backpack inventory")?;
    inventory.equipment.push((EquipmentSlot::RightHand, ViewItem {
        appearance_id: crate::gameplay_transport::item_view::appearance_of(&item.definition),
        key: ItemKey::Instance(item.item_instance_id),
        item_definition_ref: definition_ref(index, &item.definition).ok_or("equipment wire item")?,
        count: NonZeroU32::new(item.quantity).ok_or("equipped quantity")?,
        sub_type: 0,
    }));
    let mut views = SessionItemView::resume(Default::default());
    let [inventory, _] = views.snapshot(inventory, None).map_err(debug)?;
    let inventory = decode_character_inventory(&inventory.payload).map_err(debug)?;
    let carried = Request::Item(inventory.main_backpack.ok_or("backpack handle")?.handle);
    let equipped = Request::Item(inventory.equipment.first().ok_or("equipped handle")?.item.handle);
    let holder = h.root.try_issue_semantic_pass()?;

    let mut first = std::pin::pin!(DurabilityRoot::with_holder_owner(
        owner.inspection_command(admitted, 1, carried, Some(&views)),
    ));
    assert!(poll_fn(|cx| Poll::Ready(first.as_mut().poll(cx))).await.is_pending());
    let entered = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let mut second = std::pin::pin!(DurabilityRoot::with_holder_owner(PAUSE_ITEM_LOOKUP.scope(
        Cell::new(Some((false, (Arc::clone(&entered), Arc::clone(&resume))))),
        owner.inspection_command(admitted, 2, equipped, Some(&views)),
    )));
    tokio::select! {
        _ = entered.notified() => {},
        reply = &mut second => return Err(format!("equipped inspection ended before lookup: {reply:?}").into()),
    }
    assert!(owner.spell_lane.try_observe_read_fence().is_some(), "equipped lookup holds the lane");
    resume.notify_one();
    assert!(poll_fn(|cx| Poll::Ready(second.as_mut().poll(cx))).await.is_pending());
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    assert!(matches!(h.root.try_issue_semantic_pass(), Err(DurabilityError::RootUnavailable)));
    let (first, second) = tokio::join!(first, second);
    assert_eq!(first.status, 1, "carried inspection: {first:?}");
    assert_eq!(second.status, 1, "equipped inspection: {second:?}");
    eprintln!("CHANNEL_CARRIED_AND_EQUIPPED_INSPECTIONS POSTGRES_CASE_COMPLETED");
    Ok(())
}

// The activity fixture has its own durable content pin. Use the native item
// definitions for the move with that fixture's digest.
struct MoveContent<'a>([u8; 32], NativeItemWeights<'a>);

impl ItemWeightLookup for MoveContent<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.0
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        self.1.weight_of(definition)
    }
}

impl ItemLoopContent for MoveContent<'_> {
    fn loop_content_digest(&self) -> [u8; 32] {
        self.0
    }

    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        self.1.loop_facts(definition)
    }
}

async fn scenario(h: &Harness) -> TestResult {
    let entered = super::activity_runtime_fixtures::enter_fixture(h).await?;
    let fence = entered.fence;
    let scope = fence.runtime_scope;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3031", 5)]).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;

    let assignment = h
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(debug)?
        .ok_or("Instance assignment")?;
    let (controller, pin) = activated_with_loot_tables(scope.world_id(), None);
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        scope,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        assignment.ownership_generation,
        assignment.source_revision,
        &assignment.decision_identity,
        2,
        pin.into_channel_pin(),
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(fence.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    runtime
        .bind_attacker_lease(
            actor,
            fence.game_session_id,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.runtime = (&runtime).into();
    owner.active_generation = Some(active);
    owner.spell_lane = SpellLane::for_scope(scope);

    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(fence.game_session_id)
        .await?;
    let mut admitted = deps.admitted;
    admitted.game_session_id = fence.game_session_id;
    admitted.runtime_actor = Some(actor);
    admitted.item_fence = Some(fence);
    admitted.continuity.connection_generation = current.current_connection_generation().get();

    let backpack = h
        .root
        .read_character_backpack(&authority, fence.character_id)
        .await?;
    let mut views = SessionItemView::resume(Default::default());
    let [inventory, _] = views
        .snapshot(
            inventory_from_backpack(backpack.as_ref(), |item| definition_ref(index, item))
                .ok_or("backpack inventory")?,
            None,
        )
        .map_err(debug)?;
    let handle = decode_character_inventory(&inventory.payload)
        .map_err(debug)?
        .main_backpack
        .ok_or("backpack handle")?
        .handle;
    let request = Request::Item(handle);
    assert_eq!(
        owner
            .inspection_command(admitted, 1, request, Some(&views))
            .await
            .status,
        1
    );

    let pin = entered.request.destination_content;
    let cell = entered.request.participants[0].destination_cell;
    let ground = LoopGround {
        spatial_position: [
            cell.x.to_be_bytes().as_slice(),
            cell.y.to_be_bytes().as_slice(),
            cell.floor.to_be_bytes().as_slice(),
        ]
        .concat(),
        map_revision: pin
            .map_revision_digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        content_revision: entered.request.content_revision,
        placement_context: pin.coordinate_frame_digest.to_vec(),
    };
    let content = MoveContent(pin.server_artifact_digest, NativeItemWeights(native));
    for (verification, move_request) in [
        (
            false,
            LoopMoveRequest {
                item: id(71),
                count: None,
                pickup_cell: None,
                destination: LoopDestination::Ground(ground.clone()),
            },
        ),
        (
            true,
            LoopMoveRequest {
                item: id(71),
                count: None,
                pickup_cell: Some(ground.spatial_position.clone()),
                destination: LoopDestination::MainBackpack,
            },
        ),
    ] {
        let entered = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let id = if verification { 3 } else { 2 };
        let mut inspection = std::pin::pin!(PAUSE_ITEM_LOOKUP.scope(
            Cell::new(Some((verification, (entered.clone(), resume.clone())))),
            owner.inspection_command(admitted, id, request, Some(&views)),
        ));
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                reply = &mut inspection => Err(format!("inspection finished before lookup raced: {reply:?}")),
                () = entered.notified() => Ok(()),
            }
        }).await??;

        let command = CommandRef::new(
            fence.game_session_id,
            CommandId::new(id + 10).map_err(debug)?,
        );
        let mut movement = std::pin::pin!(async {
            let permit = owner
                .spell_lane
                .acquire()
                .await
                .map_err(|_| "Instance lane unavailable")?;
            let moved = h
                .root
                .commit_item_loop_move(
                    &permit,
                    &authority,
                    &h.node,
                    &fence,
                    command,
                    &content,
                    move_request,
                )
                .await?
                .map_err(debug)?;
            Ok::<_, Box<dyn std::error::Error>>(moved)
        });

        // The first poll checks out the holder and starts the transaction. Keep
        // the move parked until inspection has tried its lookup against that holder.
        assert!(
            poll_fn(|cx| Poll::Ready(movement.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        assert!(matches!(
            h.root.try_issue_semantic_pass(),
            Err(DurabilityError::RootUnavailable)
        ));
        resume.notify_one();
        let first_result = poll_fn(|cx| Poll::Ready(inspection.as_mut().poll(cx))).await;
        let moved = movement.await?;
        assert!(!moved.replayed);
        let reply = match first_result {
            Poll::Ready(reply) => reply,
            Poll::Pending => inspection.await,
        };
        assert_eq!(reply.status, 1, "verification={verification}: {reply:?}");
        assert_eq!(reply.items.len(), 1);
    }

    eprintln!("INSPECTION_INSTANCE_POSTGRES_RETRIES_DURING_ITEM_MOVE POSTGRES_CASE_COMPLETED");
    Ok(())
}
