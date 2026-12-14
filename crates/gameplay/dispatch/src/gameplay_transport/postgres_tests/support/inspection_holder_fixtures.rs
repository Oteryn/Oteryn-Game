//! Shared Channel inspection fixture used by every PostgreSQL shard.
use super::{
    TestResult,
    fixture::{Harness, debug, id},
};
use crate::durability::DurabilityError;
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    inspection::PAUSE_ITEM_LOOKUP,
    item_ref_admission::definition_ref,
    item_view::{SessionItemView, inventory_from_backpack},
};
use oteryn_protocol_oteryn::{
    inspection::Request, item_view::decode_character_inventory_with_equip_drop,
};
use std::{
    cell::Cell,
    future::{Future, poll_fn},
    sync::Arc,
    task::Poll,
};
use tokio::sync::Notify;

pub(super) async fn channel_overlap(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::item_view::{ItemKey, ViewItem};
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, durable_slot};
    use std::num::NonZeroU32;

    let slot = EquipmentSlot::RightHand;
    let storage_slot = durable_slot(slot).ok_or("durable inspection slot")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let equipped = sqlx::query("WITH item AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING character_id,world_id,item_instance_id,placed_transaction_id) INSERT INTO game_character_equipment_slots(character_id,world_id,item_instance_id,placed_transaction_id,slot) SELECT character_id,world_id,item_instance_id,placed_transaction_id,$2 FROM item")
        .bind(id(71).as_slice()).bind(i16::from(storage_slot)).execute(&mut *tx).await?;
    assert_eq!(equipped.rows_affected(), 1);
    tx.commit().await?;

    let fence = admitted.item_fence.ok_or("inspection item fence")?;
    let backpack = h
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await?;
    let content = owner
        .runtime
        .lock()
        .await
        .content_pin()
        .server_artifact_digest();
    let equipment = h
        .root
        .read_movement_equipment(owner.character, owner.holder, &fence, content)
        .await
        .map_err(debug)?;
    let item = equipment
        .equipment()
        .items
        .first()
        .ok_or("equipped inspection item")?;
    let mut inventory =
        inventory_from_backpack(backpack.as_ref(), |item| definition_ref(index, item))
            .ok_or("inspection backpack inventory")?;
    inventory.equipment.push((
        slot,
        ViewItem {
            appearance_id: crate::gameplay_transport::item_view::appearance_of(&item.definition),
            key: ItemKey::Instance(item.item_instance_id),
            item_definition_ref: definition_ref(index, &item.definition)
                .ok_or("equipment wire item")?,
            count: NonZeroU32::new(item.quantity).ok_or("equipped quantity")?,
            sub_type: 0,
        },
    ));
    let mut views = SessionItemView::resume(Default::default()).with_equip_drop();
    let [inventory, _] = views.snapshot(inventory, None).map_err(debug)?;
    let inventory =
        decode_character_inventory_with_equip_drop(&inventory.payload, true).map_err(debug)?;
    let carried = Request::Item(inventory.main_backpack.ok_or("backpack handle")?.handle);
    let equipped = Request::Item(
        inventory
            .equipment
            .first()
            .ok_or("equipped handle")?
            .item
            .handle,
    );
    let holder = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;

    let mut first = std::pin::pin!(DurabilityRoot::with_holder_owner(owner.inspection_command(
        admitted,
        1,
        carried,
        Some(&views)
    ),));
    assert!(
        poll_fn(|cx| Poll::Ready(first.as_mut().poll(cx)))
            .await
            .is_pending()
    );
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
    assert!(
        owner.spell_lane.try_observe_read_fence().is_some(),
        "equipped lookup must leave the spell lane available"
    );
    resume.notify_one();
    assert!(
        poll_fn(|cx| Poll::Ready(second.as_mut().poll(cx)))
            .await
            .is_pending()
    );
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    assert!(matches!(
        crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass()),
        Err(DurabilityError::RootNotReady)
    ));
    let (first, second) = tokio::join!(first, second);
    assert_eq!(first.status, 1, "carried inspection: {first:?}");
    assert_eq!(second.status, 1, "equipped inspection: {second:?}");
    eprintln!("CHANNEL_CARRIED_AND_EQUIPPED_INSPECTIONS POSTGRES_CASE_COMPLETED");
    Ok(())
}
