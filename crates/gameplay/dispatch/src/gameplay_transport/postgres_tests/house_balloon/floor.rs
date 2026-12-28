//! Drags between the backpack and the floor of a named House through the real move command.
use super::*;
use crate::durability::house_interior::load_house_interior_in_transaction;
use crate::durability::item_loop_move::{HouseMoveBinding, LoopMoveRefusal, LoopMoveReplay};
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView};
use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

/// (main backpack entries, floor position) of one item; each is absent or its only custody.
async fn places(h: &Harness, item: [u8; 16]) -> TestResult<(i64, Option<Vec<u8>>)> {
    let carried = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    let floor = sqlx::query_scalar(
        "SELECT spatial_position FROM game_item_house_interior_locations WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_optional(&h.pool)
    .await?;
    Ok((carried, floor))
}

async fn floor_receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_item_transfer_receipts WHERE shape BETWEEN 5 AND 7",
    )
    .fetch_one(&h.pool)
    .await?)
}

/// Put the bag on the actor's own tile as the House owner's property.
async fn seed_owner_bag(h: &Harness, at: [i32; 3]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(72).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,2,encode($5,'hex')::uuid)")
        .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(HOUSE)
        .bind(at.map(i32::to_be_bytes).concat()).bind(id(75).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
        .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(101).as_slice())
        .bind(id(75).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    owned: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("House floor actor")?;
    let fence = admitted.item_fence.ok_or("House floor fence")?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let request = |item, count, target| LoopMove {
        item: ItemKey::Instance(item),
        count,
        target,
        slot: None,
    };
    let floor = i16::try_from(-POSITION[2])?;
    let tile = LoopTarget::Ground(WorldTilePosition {
        x: POSITION[0],
        y: POSITION[1],
        floor,
    });
    let bytes = POSITION.map(i32::to_be_bytes).concat();
    let gold = id(73);
    let refused = LoopMoveResult::Refused;

    let far = LoopTarget::Ground(WorldTilePosition {
        x: POSITION[0] + 5,
        y: POSITION[1],
        floor,
    });
    assert_eq!(
        owner
            .move_loop_item(actor, command(100), request(gold, None, far))
            .await,
        LoopMoveResult::TooFar
    );
    assert_eq!(
        owner
            .move_loop_item(actor, command(101), request(gold, Some(4), tile))
            .await,
        refused(LoopMoveRefusal::NotSupported),
        "the House writer cannot split a stack"
    );
    assert_eq!(places(h, gold).await?, (1, None));

    // The drop, bound to its wire payload as the connection sends it.
    let wire = b"house-floor-drop".as_slice();
    let binding = HouseMoveBinding {
        wire,
        source_parent: None,
    };
    for attempt in ["first", "repeated"] {
        assert_eq!(
            owner
                .move_loop_item_with_source_from_wire(
                    actor,
                    command(102),
                    request(gold, None, tile),
                    false,
                    binding,
                    None,
                )
                .await,
            LoopMoveResult::Committed,
            "{attempt} drop"
        );
        assert_eq!(places(h, gold).await?, (0, Some(bytes.clone())));
        assert_eq!(floor_receipts(h).await?, 1);
    }
    assert_eq!(
        owner
            .committed_house_loop_move(actor, command(102), wire)
            .await
            .map_err(debug)?,
        Some(LoopMoveReplay::Moved)
    );
    assert_eq!(
        owner
            .committed_house_loop_move(actor, command(102), b"other payload")
            .await
            .map_err(debug)?,
        Some(LoopMoveReplay::Conflicting)
    );

    // A fresh view and a fresh load of the interior both hold the one dropped stack.
    let mut view = SessionMapView::default();
    let mut items = SessionItemView::resume(Default::default()).with_map_view();
    let update = owner
        .observe_house_item_map(admitted, &mut view, &mut items)
        .await
        .ok_or("House map observer")?
        .map_err(debug)?
        .ok_or("House map snapshot")?;
    let MapUpdate::Snapshot(snapshot) = update else {
        return Err("expected fresh House snapshot".into());
    };
    let map = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
        .map_err(debug)?;
    let reference = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1"))
        .ok_or("gold definition")?;
    let shown = map
        .tiles
        .iter()
        .flat_map(|tile| &tile.items)
        .filter(|item| {
            item.definition == oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference)
        })
        .count();
    assert_eq!(shown, 1, "the dropped stack is on the House map");
    let mut tx = h.pool.begin().await?;
    let loaded = load_house_interior_in_transaction(
        &mut tx,
        &HouseId::new(admitted.world_id, HOUSE).ok_or("House")?,
        fence.scope_ownership_generation.get(),
        owner.holder,
    )
    .await
    .map_err(debug)?;
    tx.rollback().await?;
    let stacks: Vec<_> = loaded
        .items
        .iter()
        .filter(|item| item.item_instance_id == gold)
        .collect();
    assert_eq!(stacks.len(), 1);
    assert_eq!(stacks[0].quantity, 10);

    // The connection asks the receipt before it runs a repeated command.
    let wire = b"house-floor-pick-up".as_slice();
    assert_eq!(
        owner
            .move_loop_item_with_source_from_wire(
                actor,
                command(103),
                request(gold, None, LoopTarget::MainBackpack),
                false,
                HouseMoveBinding {
                    wire,
                    source_parent: None,
                },
                None,
            )
            .await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        owner
            .committed_house_loop_move(actor, command(103), wire)
            .await
            .map_err(debug)?,
        Some(LoopMoveReplay::Moved)
    );
    assert_eq!(places(h, gold).await?, (1, None));
    assert_eq!(floor_receipts(h).await?, 2);
    // The first drop answers its receipt and does not drop the stack again.
    assert_eq!(
        owner
            .move_loop_item_with_source_from_wire(
                actor,
                command(102),
                request(gold, None, tile),
                false,
                binding,
                None,
            )
            .await,
        LoopMoveResult::Committed
    );
    assert_eq!(places(h, gold).await?, (1, None));
    assert_eq!(floor_receipts(h).await?, 2);
    if owned {
        return Ok(());
    }

    let at = {
        let runtime = owner.runtime.lock().await;
        let state = runtime
            .house_actor_state(actor, admitted.game_session_id)
            .map_err(debug)?;
        [
            state.position.x,
            state.position.y,
            i32::from(state.position.floor),
        ]
    };
    seed_owner_bag(h, at).await?;
    assert_eq!(
        owner
            .move_loop_item(actor, command(104), request(id(72), None, tile))
            .await,
        LoopMoveResult::Committed,
        "a guest may move the owner's item over the floor"
    );
    assert_eq!(places(h, id(72)).await?, (0, Some(bytes.clone())));
    assert_eq!(
        owner
            .move_loop_item(
                actor,
                command(105),
                request(id(72), None, LoopTarget::MainBackpack)
            )
            .await,
        refused(LoopMoveRefusal::HouseAccess),
        "a guest cannot carry the owner's item away"
    );

    super::container::revoke_guest(h).await?;
    let receipts = floor_receipts(h).await?;
    for (command_id, item, target) in [(106, gold, tile), (107, id(72), LoopTarget::MainBackpack)] {
        assert_eq!(
            owner
                .move_loop_item(actor, command(command_id), request(item, None, target))
                .await,
            refused(LoopMoveRefusal::HouseAccess)
        );
    }
    assert_eq!(places(h, gold).await?, (1, None));
    assert_eq!(places(h, id(72)).await?, (0, Some(bytes)));
    assert_eq!(floor_receipts(h).await?, receipts);
    Ok(())
}
