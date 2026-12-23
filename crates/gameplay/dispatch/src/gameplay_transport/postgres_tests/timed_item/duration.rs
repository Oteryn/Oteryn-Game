use super::*;
use oteryn_protocol_oteryn::item_view::{
    COMMAND_TYPE_ITEM_MOVE_INTENT, EquipmentSlot, ItemMoveDestination, ItemMoveIntent,
    ItemMoveSelection, encode_item_move_intent_for,
};

async fn move_item(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    handle: ItemHandle,
    destination: ItemMoveDestination,
) -> TestResult<AdmittedSession> {
    let intent = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: handle,
            destination,
        },
        ItemMoveSelection {
            equip_drop: true,
            container_tree: true,
            world_interaction: false,
            manual_sort: false,
        },
    )
    .map_err(debug)?;
    let (result, admitted) = exchange_kind(
        owner,
        admitted,
        COMMAND_TYPE_ITEM_MOVE_INTENT,
        &[(command, intent)],
    )
    .await?;
    assert_eq!(result.len(), 1);
    assert_eq!(
        oteryn_protocol_oteryn::item_view::decode_item_move_result(&result[0]).map_err(debug)?,
        oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
    );
    Ok(admitted)
}
async fn stored(h: &Harness) -> TestResult<(String, Option<i64>, String)> {
    Ok(sqlx::query_as("SELECT i.definition_production_key,t.remaining_ms,t.state_revision::text FROM game_item_instances i JOIN game_item_timed_states t USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid").bind(id(90).as_slice()).fetch_one(&h.pool).await?)
}
async fn writes(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_item_timed_state_writes WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(90).as_slice()).fetch_one(&h.pool).await?)
}
pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
) -> TestResult<AdmittedSession> {
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, 12, CAPABILITY_TIMED_ITEM_V1],
        )
        .ok_or("equip selection")?;
    admitted = move_item(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        live_item_handle(owner, &admitted, id(90)).await?,
        ItemMoveDestination::Equipment(EquipmentSlot::Feet),
    )
    .await?;
    let equipped = crate::gameplay_transport::equipment_move::read_current_equipment(
        owner,
        admitted.game_session_id,
    )
    .await
    .ok_or("equipped boots")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    assert_eq!(
        crate::gameplay_transport::equipment_move::equipment_effects_owner::speed_term(
            &equipped, native
        ),
        Some(0),
        "timed boots preserve the real movement speed consumer"
    );
    // The equip settles the worn time since its own commit: exactly one row. (The settlement
    // reads the database first, so the commit is at least one millisecond old.)
    let equip_writes = writes(h).await?;
    assert_eq!(equip_writes, 1);
    owner.clock_origin -= std::time::Duration::from_millis(60_001);
    owner.tick_timed_items().await;
    let checkpoint = stored(h).await?;
    assert_eq!(checkpoint.0, "oteryn:item.tibia.i6529");
    assert!(
        checkpoint
            .1
            .is_some_and(|remaining| (14_330_000..14_340_000).contains(&remaining))
    );
    assert_eq!(checkpoint.2, (equip_writes + 1).to_string());
    // Unequip drains accrued time; time in the backpack never consumes the budget.
    admitted = move_item(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        live_item_handle(owner, &admitted, id(90)).await?,
        ItemMoveDestination::MainBackpack,
    )
    .await?;
    let paused = stored(h).await?;
    owner.clock_origin -= std::time::Duration::from_secs(100);
    owner.tick_timed_items().await;
    assert_eq!(stored(h).await?, paused, "backpack duration is paused");
    // The same frozen budget follows custody through the real depot owner.
    let frozen:serde_json::Value=sqlx::query_scalar("SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(90).as_slice()).fetch_one(&h.pool).await?;
    let fence=owner.current_quest_fence(admitted.game_session_id).await.map_err(|_|"depot fence")?.ok_or("current depot fence")?.item_fence();
    let permit=owner.optional_spell_lane_permit().await.ok_or("depot lane")?;
    let weights=crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
    for (number,deposit) in [(920,true),(921,false)] {
        let moved=owner.root.commit_depot_move(&permit,owner.character,owner.holder,&fence,
            crate::foundation::CommandRef::new(fence.game_session_id,crate::foundation::CommandId::new(number).map_err(debug)?),&weights,
            crate::durability::item_loop_move::DepotMove{town:1,box_number:1,deposit,request_digest:[if deposit {20} else {21};32],premium:crate::domain::premium::PremiumGate::CLOSED},id(90)).await.map_err(debug)?;
        assert!(moved.is_ok(),"frozen duration depot movement: {moved:?}");
        assert_eq!(sqlx::query_scalar::<_,serde_json::Value>("SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(90).as_slice()).fetch_one(&h.pool).await?,frozen);
    }
    drop(permit);
    admitted = move_item(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        live_item_handle(owner, &admitted, id(90)).await?,
        ItemMoveDestination::Equipment(EquipmentSlot::Feet),
    )
    .await?;
    let before = stored(h).await?;
    let before_writes = writes(h).await?;
    // The owner clock, with no client packet, expires the remaining active budget.
    owner.clock_origin -= std::time::Duration::from_millis(14_400_001);
    owner.tick_timed_items().await;
    assert_eq!(
        stored(h).await?,
        (
            "oteryn:item.tibia.i6530".into(),
            None,
            (before.2.parse::<u64>()? + 1).to_string()
        )
    );
    assert_eq!(writes(h).await?, before_writes + 1);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("current")?;
    assert_eq!(
        owner
            .root
            .read_timed_row(owner.character, owner.holder, fence, id(90))
            .await
            .map_err(debug)?
            .ok_or("spent row")?
            .values,
        None
    );
    owner.tick_timed_items().await;
    assert_eq!(
        writes(h).await?,
        before_writes + 1,
        "expiry is exactly once"
    );
    Ok(admitted)
}

pub(super) async fn expired_boots_refusals(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
    aldo: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let inventory = owner
        .observe_character_inventory(actor, admitted.game_session_id)
        .await
        .ok_or("expired boots inventory")?;
    if !inventory
        .main_backpack
        .iter()
        .chain(&inventory.entries)
        .any(|entry| entry.key == ItemKey::Instance(id(90)))
    {
        let command = admitted.continuity.next_command_id;
        let handle = live_item_handle(owner, &admitted, id(90)).await?;
        admitted = move_item(owner, admitted, command, handle, ItemMoveDestination::MainBackpack).await?;
    }
    let target = live_item_handle(owner, &admitted, id(90)).await?;

    let revision: u64 = stored(h).await?.2.parse()?;
    assert!(revision > 1, "expiry must leave an older nonzero revision");
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let inspect = TimedItemIntent {
        action: TimedAction::Inspect,
        target,
        expected_revision: 0,
        npc: None,
    };
    let repair = TimedItemIntent {
        action: TimedAction::Repair,
        npc: Some(aldo),
        ..inspect
    };
    let before = writes(h).await?;
    let legacy_start = admitted.continuity.next_command_id;
    let (legacy, mut admitted) = exchange(
        owner,
        admitted,
        &[
            (legacy_start, intent_bytes(inspect)?),
            (legacy_start + 1, intent_bytes(repair)?),
        ],
    )
    .await?;
    assert_eq!(
        legacy,
        [
            vec![8, 2, 16, 0, 40, 0, 48, 0],
            vec![8, 3, 16, 0, 40, 0, 48, 0],
        ],
        "capability-39 sessions must receive the original refusal bytes"
    );
    assert_eq!(
        decode_timed_item_result(&legacy[1]).map_err(debug)?,
        TimedItemResult::refused(TimedDisposition::Stale)
    );
    assert_eq!(writes(h).await?, before);

    // The second connection's commands need their own timed-item rate window.
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let mut supported = admitted.continuity.selected_capabilities.as_slice().to_vec();
    supported.push(CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1);
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &supported,
        )
        .ok_or("timed refusal revision selection")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1)
    );

    let target = live_item_handle(owner, &admitted, id(90)).await?;
    let inspect = TimedItemIntent { target, ..inspect };
    let repair = TimedItemIntent { target, ..repair };
    let matrix_start = admitted.continuity.next_command_id;
    let mut commands = vec![(matrix_start, intent_bytes(inspect)?)];
    for (number, expected_revision) in [
        (matrix_start + 1, 0),
        (matrix_start + 2, revision + 1),
        (matrix_start + 3, revision - 1),
    ] {
        commands.push((number, intent_bytes(TimedItemIntent {
            expected_revision,
            ..repair
        })?));
    }
    let (results, admitted) = exchange(owner, admitted, &commands).await?;
    assert_eq!(results.len(), commands.len());
    for ((number, _), bytes) in commands.iter().zip(results) {
        let result =
            decode_timed_item_result_with_refusal_revision(&bytes).map_err(debug)?;
        let expected = if *number == matrix_start {
            TimedDisposition::Rejected
        } else {
            TimedDisposition::Stale
        };
        assert_eq!(result.disposition, expected, "command {number}");
        assert_eq!(result.revision, revision, "command {number} must disclose the current timed revision");
    }
    assert_eq!(writes(h).await?, before, "wrong revisions must never repair the boots");

    let corrected = intent_bytes(TimedItemIntent {
        target: live_item_handle(owner, &admitted, id(90)).await?,
        expected_revision: revision,
        ..repair
    })?;
    let corrected_command = admitted.continuity.next_command_id;
    let (results, _) = exchange(owner, admitted, &[(corrected_command, corrected)]).await?;
    assert_eq!(results.len(), 1);
    let repaired = result_value(&results[0])?;
    assert_eq!(repaired.disposition, TimedDisposition::Ok);
    assert_eq!(repaired.revision, revision + 1);
    assert_eq!(repaired.fee_gold, 10_000);
    assert_eq!(writes(h).await?, before + 1);
    eprintln!("POSTGRES_CASE_COMPLETED expired_boots_refusals");
    Ok(())
}
