use super::*;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::AdmittedSession,
    item_view::{InventoryItems, ItemKey, SessionItemView},
};

#[test]
fn quick_loot_resolves_visible_targets_and_refuses_retired_or_wrong_view_handles() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-session-fence", || {
        scenario_with_loot(LootScenario::TargetFence)
    })
}

#[test]
fn quick_loot_v2_reconciles_a_lost_acknowledgement_through_resume() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-v2-lost-ack", || {
        scenario_with_loot(LootScenario::LostAck(Some(QuickLootTargetVersion::V2)))
    })
}

pub(super) async fn check_targets(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    items: &[[u8; 16]],
    assign: QuickLootRequest,
) -> TestResult {
    let near = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
        .try_into()
        .map_err(|_| "near cell")?;
    fixture_corpse(pool, corpse, near, id(41), 0).await?;
    assert!(owner.runtime.lock().await.visible_corpses().is_empty());

    let mut view = SessionItemView::resume(admitted.continuity.item_view).with_map_view();
    let corpse_key = ItemKey::Instance(corpse);
    let bag_key = ItemKey::Instance(assign.recipient_id.ok_or("bag instance")?);
    let bag_view = owner
        .observe_character_inventory(
            admitted.runtime_actor.ok_or("admitted actor")?,
            admitted.game_session_id,
        )
        .await
        .ok_or("admitted inventory")?;
    view.inventory_committed(bag_view.clone()).map_err(debug)?;
    let bag = view.table().handle(&bag_key).ok_or("inventory handle")?;
    let map_handle =
        |view: &mut SessionItemView| -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
            view.map_view(&[corpse_key], |handles| Ok(handles.handle(&corpse_key)))
                .map_err(debug)?
                .ok_or_else(|| "map corpse handle".into())
        };
    let first_corpse = map_handle(&mut view)?;
    let click = |handle| QuickLootRequest {
        corpse: Some(encode_target_handle(handle)),
        ..request(QuickLootAction::Click)
    };
    let assign = |handle| QuickLootRequest {
        recipient_id: Some(encode_target_handle(handle)),
        ..assign
    };
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    };
    view.map_view(&[], |_| Ok(())).map_err(debug)?;
    view.inventory_committed(InventoryItems::default())
        .map_err(debug)?;
    let current_corpse = map_handle(&mut view)?;
    view.inventory_committed(bag_view).map_err(debug)?;
    let current_bag = view.table().handle(&bag_key).ok_or("current bag handle")?;
    assert_ne!(first_corpse, current_corpse);
    assert_ne!(bag, current_bag);

    let first = admitted.continuity.next_command_id;
    for (offset, invalid) in [
        click(first_corpse),
        assign(bag),
        click(current_bag),
        assign(current_corpse),
    ]
    .into_iter()
    .enumerate()
    {
        let payload = encode_quick_loot_target_request(QuickLootTargetVersion::V2, &invalid)
            .map_err(debug)?;
        let (status, refusal) = owner
            .quick_loot_targets(
                admitted,
                command(first + u64::try_from(offset)? + 2),
                &payload,
                invalid,
                Some(&view),
            )
            .await
            .ok_or("target refusal")?;
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(
            decode_quick_loot_refusal(&refusal).map_err(debug)?,
            QuickLootRefusal::Stale
        );
    }
    let unchanged: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_quick_loot_receipts),
                (SELECT count(*) FROM game_character_quick_loot_settings),
                (SELECT count(*) FROM game_item_corpse_container_entries
                 WHERE parent_item_instance_id=encode($1,'hex')::uuid)",
    )
    .bind(corpse.as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(unchanged, (0, 0, i64::try_from(items.len())?));

    let assignment = assign(current_bag);
    let assign_payload =
        encode_quick_loot_target_request(QuickLootTargetVersion::V1, &assignment).map_err(debug)?;
    let assigned = owner
        .quick_loot_targets(
            admitted,
            command(first),
            &assign_payload,
            assignment,
            Some(&view),
        )
        .await
        .ok_or("assignment reply")?;
    assert_eq!(assigned.0, CommandStatus::Accepted);

    let request = click(current_corpse);
    let payload =
        encode_quick_loot_target_request(QuickLootTargetVersion::V2, &request).map_err(debug)?;
    let reply = owner
        .quick_loot_targets(admitted, command(first + 1), &payload, request, Some(&view))
        .await
        .ok_or("ground corpse reply")?;
    assert_eq!(reply.0, CommandStatus::Accepted);
    assert_eq!(
        decode_quick_loot_result(&reply.1).map_err(debug)?.items,
        items
            .iter()
            .map(|&item| QuickLootItemResult {
                item,
                accepted: true
            })
            .collect::<Vec<_>>()
    );
    view.map_view(&[], |_| Ok(())).map_err(debug)?;
    assert_eq!(
        owner
            .quick_loot_targets(admitted, command(first + 1), &payload, request, Some(&view))
            .await,
        Some(reply),
        "the exact wire replays after the visible handle is retired"
    );
    let changed_version =
        encode_quick_loot_target_request(QuickLootTargetVersion::V1, &request).map_err(debug)?;
    assert_eq!(
        owner
            .quick_loot_targets(
                admitted,
                command(first + 1),
                &changed_version,
                request,
                None
            )
            .await,
        Some((
            CommandStatus::Rejected,
            encode_quick_loot_refusal(QuickLootRefusal::Rejected)
        )),
        "the same handle on the same command id cannot replay under another version"
    );
    let receipts: Vec<(Option<i32>, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT wire_command_type, wire_request FROM game_quick_loot_receipts ORDER BY command_id",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(
        receipts,
        [
            (
                Some(i32::try_from(COMMAND_TYPE_QUICK_LOOT_V2)?),
                Some(assign_payload)
            ),
            (
                Some(i32::try_from(COMMAND_TYPE_QUICK_LOOT_V2)?),
                Some(payload)
            ),
        ]
    );
    Ok(())
}
