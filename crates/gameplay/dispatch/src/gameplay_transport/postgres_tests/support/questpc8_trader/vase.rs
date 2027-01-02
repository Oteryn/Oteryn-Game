//! Fandom, The Travelling Trader Quest/Spoiler, Thursday. Moving the packed vase breaks it.
use super::{
    AdmittedSession, ComposedFreshAdmission, FreshAdmissionAuthority, Harness, TestResult,
    UseCommand, debug, quantity, stage,
};
use crate::gameplay_transport::{
    item_move::{ItemMoveStep, item_move},
    item_view::{ItemKey, ItemViewContinuity, SessionItemView},
};
use oteryn_protocol_oteryn::item_view::{
    ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
    encode_item_move_intent_for,
};

pub(super) async fn rearrange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    command_id: u64,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let game_session_id = admitted.game_session_id;
    let mut items = SessionItemView::resume(ItemViewContinuity::default())
        .with_equip_drop()
        .with_container_tree()
        .with_map_view();
    items
        .snapshot(
            owner
                .observe_character_inventory(actor, game_session_id)
                .await
                .ok_or("inventory")?,
            None,
        )
        .map_err(debug)?;
    let id: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE definition_production_key='oteryn:item.tibia.i227' AND lifecycle=1 LIMIT 1",
    )
    .fetch_one(&h.pool)
    .await?;
    let source = items
        .table()
        .handle(&ItemKey::Instance(
            id.as_slice().try_into().map_err(|_| "vase id")?,
        ))
        .ok_or("packed vase")?;
    let selection = ItemMoveSelection {
        equip_drop: true,
        container_tree: true,
        world_interaction: true,
        manual_sort: false,
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::MainBackpack,
        },
        selection,
    )
    .map_err(debug)?;
    let fence = owner
        .current_quest_fence(game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let command = UseCommand {
        game_session_id,
        command_id,
        item_fence: Some(fence.item_fence()),
    };
    for _ in 0..2 {
        let step = item_move(
            owner, actor, command, &payload, selection, false, &mut items,
        )
        .await;
        assert!(
            matches!(step, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
            "{step:?}"
        );
        assert_eq!(
            quantity(h, 227).await?,
            0,
            "moving the replacement in the backpack shatters it"
        );
    }
    let fresh = UseCommand {
        command_id: command_id + 1,
        ..command
    };
    assert!(matches!(
        item_move(owner, actor, fresh, &payload, selection, false, &mut items).await,
        ItemMoveStep::Result(ItemMoveOutcome::Stale, _)
    ));
    let retired: (i16, i64, i64) = sqlx::query_as(
        "SELECT i.lifecycle, i.quantity,
                (SELECT count(*) FROM game_item_loop_move_lines l
                 WHERE l.item_instance_id=i.item_instance_id AND l.to_kind=0)
         FROM game_item_instances i WHERE i.item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(retired, (2, 0, 1), "one retirement even after replay");
    assert_eq!(stage(h).await?, 8);
    Ok(())
}
