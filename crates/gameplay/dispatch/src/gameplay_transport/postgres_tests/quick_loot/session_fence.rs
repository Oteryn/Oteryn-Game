use super::*;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, test_quick_loot_route};
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView};
use oteryn_protocol_oteryn::ClientCommandView;

#[test]
fn quick_loot_click_accepts_durable_ground_corpse_without_runtime_projection() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run(
        "quick-loot-durable-ground",
        || scenario_with_loot(LootScenario::DurableGround),
    )
}

pub(super) async fn check_durable_ground(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    items: &[[u8; 16]],
    assign: QuickLootRequest,
) -> TestResult {
    let at = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
        .try_into()
        .map_err(|_| "near corpse cell")?;
    fixture_corpse(pool, corpse, at, id(41), 0).await?;
    assert_eq!(
        wire_requests(owner, admitted, &[(1, assign)]).await?[0].0,
        CommandStatus::Accepted
    );
    assert!(owner.runtime.lock().await.visible_corpses().is_empty());
    let key = ItemKey::Instance(corpse);
    let mut view = SessionItemView::resume(admitted.continuity.item_view).with_map_view();
    view.tree_delta(&[key], |_| Ok(Vec::new())).map_err(debug)?;
    let handle = view.table().handle(&key).ok_or("corpse handle")?;
    let payload = quick_loot_click_payload(handle);

    for map_view in [false, true] {
        if map_view {
            assert_eq!(
                view.map_view(&[key], |table| Ok(table.handle(&key)))
                    .map_err(debug)?,
                Some(handle),
            );
        }
        let (mut stream, reference) =
            super::super::item_mutation_receipt::reserve(owner, admitted, &payload)?;
        let command_id = reference.command_id().get();
        let (status, reply) = test_quick_loot_route(
            owner,
            admitted,
            ClientCommandView {
                command_id,
                command_type: COMMAND_TYPE_QUICK_LOOT,
                payload: &payload,
            },
            &view,
        )
        .await
        .ok_or("quick loot reply")?;
        if map_view {
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                decode_quick_loot_result(&reply).map_err(debug)?.items,
                items
                    .iter()
                    .map(|&item| QuickLootItemResult {
                        item,
                        accepted: true
                    })
                    .collect::<Vec<_>>()
            );
        } else {
            assert_eq!(status, CommandStatus::Rejected);
        }
        stream
            .terminalize(command_id, &reply)
            .ok_or("settled quick loot command")?;
        admitted.continuity.next_command_id += 1;
        admitted.continuity.server_sequence += 1;
    }
    Ok(())
}
