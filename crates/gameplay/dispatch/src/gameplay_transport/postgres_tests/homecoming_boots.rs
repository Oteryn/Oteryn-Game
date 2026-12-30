use super::death_ml_loss_composed_fixtures::current_fence;
use super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack;
use super::quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario};
use super::{TestResult, fixture::debug};
use crate::durability::worn_item_exchange::{
    HOMECOMING_READY, HOMECOMING_SPENT, WornItemExchange, WornItemExchanged,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    connection::UseCommand,
    equipment_move::move_equipment,
    item_move::{EquipmentMove, EquipmentMoveResult},
    item_view::ItemKey,
};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::{
    item_view::EquipmentSlot,
    world_object::{UseDisposition, UseIntent, UseTarget},
};

#[test]
fn homecoming_boots_restore_same_instance_after_persisted_hour() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_with_stack("homecoming-boots-hour", 256 << 20, || {
        const AT: Position = Position {
            x: 32600,
            y: 32200,
            floor: -7,
        };
        quest_npc_scenario(AT, Some(100), true, 16, |owner, admitted, h| {
            Box::pin(async move {
                let session = admitted.game_session_id;
                let actor = admitted.runtime_actor.ok_or("player")?;
                let fence = current_fence(owner, session).await?.item_fence();
                input_item(
                    owner,
                    fence,
                    &Offering {
                        position: Position { x: AT.x - 1, ..AT },
                        item: HOMECOMING_READY.into(),
                        count: 1,
                    },
                    80,
                    true,
                )
                .await?;
                let id: sqlx::types::Uuid = sqlx::query_scalar(
                    "SELECT item_instance_id FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1",
                ).bind(HOMECOMING_READY).fetch_one(&h.pool).await?;
                assert!(matches!(
                    move_equipment(
                        owner,
                        actor,
                        UseCommand {
                            game_session_id: session,
                            command_id: 600,
                            item_fence: Some(fence)
                        },
                        EquipmentMove::Equip {
                            item: ItemKey::Instance(*id.as_bytes()),
                            to: EquipmentSlot::Feet
                        }
                    )
                    .await,
                    EquipmentMoveResult::Committed
                ));
                let native = owner
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .ok_or("native items")?;
                let slot = oteryn_protocol_oteryn::item_view::durable_slot(EquipmentSlot::Feet)
                    .ok_or("boots slot")?;
                let command = CommandRef::new(session, CommandId::new(601).map_err(debug)?);
                assert_eq!(
                    owner
                        .root
                        .exchange_worn_item(
                            owner.character,
                            owner.holder,
                            fence,
                            WornItemExchange {
                                command,
                                from: HOMECOMING_READY.into(),
                                to: HOMECOMING_SPENT.into(),
                                slots: vec![i16::from(slot)],
                                source: Some(*id.as_bytes()),
                                content_digest: native.source_digest(),
                            }
                        )
                        .await?,
                    WornItemExchanged::Exchanged
                );
                let definition = || async {
                    sqlx::query_scalar::<_, String>(
                        "SELECT i.definition_production_key FROM game_item_instances i JOIN game_character_equipment_slots s USING(item_instance_id) WHERE i.item_instance_id=$1",
                    ).bind(id).fetch_one(&h.pool).await
                };
                assert_eq!(definition().await?, HOMECOMING_SPENT);
                let owner = &*owner;
                let use_boots = |command_id| async move {
                    let quest = owner.quests();
                    let inventory = quest.use_inventory(fence).await.map_err(debug)?;
                    let item = std::num::NonZeroU64::new(1).ok_or("boots handle")?;
                    let answer = quest
                        .use_item_script(
                            actor,
                            UseCommand {
                                game_session_id: session,
                                command_id,
                                item_fence: Some(fence),
                            },
                            &UseIntent {
                                target: UseTarget::Item(item),
                                use_with: None,
                                use_with_map_item: None,
                                use_with_position: None,
                            },
                            Some(*id.as_bytes()),
                            &inventory,
                        )
                        .await
                        .ok_or("spent boots should have a USE handler")?;
                    assert_eq!(answer.disposition, UseDisposition::Committed);
                    quest.pay_due_script_debts().await;
                    Ok::<(), Box<dyn std::error::Error>>(())
                };
                use_boots(602).await?;
                assert_eq!(definition().await?, HOMECOMING_SPENT);
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE game_worn_item_exchanges SET occurred_at_ms=occurred_at_ms-3600000 WHERE item_instance_id=$1")
                    .bind(id).execute(&mut *tx).await?;
                tx.commit().await?;
                use_boots(603).await?;
                assert_eq!(definition().await?, HOMECOMING_READY);
                eprintln!(
                    "PG_EXECUTED homecoming_boots_restore_same_instance_after_persisted_hour"
                );
                Ok(())
            })
        })
    })
}
