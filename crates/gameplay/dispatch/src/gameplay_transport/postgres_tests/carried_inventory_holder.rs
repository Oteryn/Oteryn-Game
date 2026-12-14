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
