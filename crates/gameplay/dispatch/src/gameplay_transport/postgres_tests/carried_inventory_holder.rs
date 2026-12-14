use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::gameplay_transport::{
    HOLDER_TICKET_REGISTERED, fixture_checkout,
    item_ref_admission::{BEFORE_CARRIED_INVENTORY_READ, observe_character_inventory},
};
use std::{cell::RefCell, sync::Arc, time::Duration};
use tokio::sync::Notify;

#[test]
fn initial_channel_inventory_retries_typed_busy_after_current_fence() -> TestResult {
    item_look_fixtures::large_stack(|| {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "carried_inventory_holder", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) = production_generation_with_pin(world, "content-1")?;
            let active = controller.active().ok_or("active content")?;
            let room = pin.qualified_room().clone();
            let deps = Dependencies::with_content(
                pin.into_channel_pin(), room, crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.runtime.lock().await.initialize_first_entry_position(deps.actor)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            deps.initialize(&owner).await;
            item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3031", 1)]).await?;
            let entered = Arc::new(Notify::new());
            let proceed = Arc::new(Notify::new());
            let queued = Arc::new(Notify::new());
            let mut reading = Box::pin(crate::durability::DurabilityRoot::with_holder_owner(
                HOLDER_TICKET_REGISTERED.scope(
                    Arc::clone(&queued),
                    BEFORE_CARRIED_INVENTORY_READ.scope(
                        RefCell::new(Some((Arc::clone(&entered), Arc::clone(&proceed)))),
                        observe_character_inventory(&owner, deps.admitted.game_session_id),
                    ),
                ),
            ));
            tokio::time::timeout(Duration::from_secs(5), async {
                tokio::select! {
                    result = &mut reading => Err(format!("inventory completed before its carried read: {}", result.is_some())),
                    () = entered.notified() => Ok(()),
                }
            }).await??;
            let held = fixture_checkout(h.root.checkout_semantic_pass())?;
            proceed.notify_one();
            tokio::time::timeout(Duration::from_secs(5), async {
                tokio::select! {
                    result = &mut reading => Err(format!("initial inventory abandoned the refused checkout: {}", result.is_some())),
                    () = queued.notified() => Ok(()),
                }
            }).await??;
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            assert!(tokio::time::timeout(Duration::from_secs(5), reading).await?.is_some());
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn initial_equipped_inventory_uses_one_holder_postgres() -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::{
        connection::FreshAdmissionAuthority, item_view::{ItemKey, SessionItemView},
    };
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    use std::future::{Future, poll_fn};
    use std::task::Poll;

    item_look_fixtures::large_stack(|| {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "joined_equipment_inventory", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) = production_generation_with_pin(world, "content-1")?;
            let active = controller.active().ok_or("active content")?;
            let room = pin.qualified_room().clone();
            let frame = pin.frame_binding().digest();
            let deps = Dependencies::with_content(
                pin.into_channel_pin(), room, crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.runtime.lock().await.initialize_first_entry_position(deps.actor)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            deps.initialize(&owner).await;
            deps.bind_current_lease(&owner).await?;
            item_look_fixtures::seed_main_backpack(&h, &[
                ("oteryn:item.tibia.i3031", 1),
                ("oteryn:item.tibia.i3354", 1),
            ]).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4) ON CONFLICT DO NOTHING")
                .bind(owner.world_id.as_bytes().as_slice()).bind(owner.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(owner.world_id.as_bytes().as_slice()).bind(owner.channel_id.as_bytes().as_slice())
                .bind(active.identity().server_artifact_digest().as_slice())
                .bind(active.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
                .execute(&h.pool).await?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision)
                         VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            let equipped: i16 = sqlx::query_scalar(
                "WITH moved AS (
                     DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid
                     RETURNING character_id,world_id,item_instance_id,placed_transaction_id
                 )
                 INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id)
                 SELECT character_id,world_id,1,item_instance_id,placed_transaction_id FROM moved
                 RETURNING slot",
            ).bind(id(72).as_slice()).fetch_one(&mut *tx).await?;
            assert_eq!(equipped, 1);
            tx.commit().await?;

            let mut admitted = deps.admitted;
            admitted.item_fence = owner
                .current_quest_fence_durable(admitted.game_session_id).await?
                .map(|fence| fence.item_fence());
            assert!(admitted.item_fence.is_some());
            let view = SessionItemView::resume(admitted.continuity.item_view).with_equip_drop();
            let read = || owner.observe_join_inventory(deps.actor, admitted, &view);
            let expected = read().await.ok_or("baseline inventory projection")?;
            assert_eq!(expected.entries.len(), 1);
            assert_eq!(expected.entries[0].key, ItemKey::Instance(id(71)));
            assert_eq!(expected.equipment.len(), 1);
            assert_eq!(expected.equipment[0].0, EquipmentSlot::Head);
            assert_eq!(expected.equipment[0].1.key, ItemKey::Instance(id(72)));

            {
                let mut reading = std::pin::pin!(DurabilityRoot::with_holder_owner(read()));
                let first = poll_fn(|cx| Poll::Ready(reading.as_mut().poll(cx))).await;
                assert!(first.is_pending() && !h.root.is_ready());
                let queued = DurabilityRoot::with_holder_owner(async { h.root.holder_waiter() })
                    .await
                    .ok_or("reserve the next checkout for a different owner")?;
                assert_eq!(reading.await, Some(expected));
                drop(queued);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
