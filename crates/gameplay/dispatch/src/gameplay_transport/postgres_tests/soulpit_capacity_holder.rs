use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::soulpit_shared_entry_fixtures::{admit, prepare_source};
use super::{Dependencies, TestResult, id, initialize_positioned_actor_with_lease};
use crate::domain::soulpit::SPAWN_DELAY_MICROS;
use crate::durability::DurabilityRoot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::soulpit::{SoulpitAction, SoulpitStepRequest};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::soulpit::SharedSoulpitOwner;
use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, item_fence_of};
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use std::future::{Future, poll_fn};
use std::task::Poll;
use tokio::time::timeout;

#[test]
fn soulpit_discovery_and_write_preserve_capacity_holder_budget_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "soulpit_capacity_holder", true, false)
            .await?;
        let evidence = prepare_source(&h).await?;
        let deps = Dependencies::new()?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        let mut admitted = deps.admitted;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                admitted.world_id,
                None,
            );
        owner.active_generation = controller.active();
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(
                true,
                owner.active_generation,
            ),
            oteryn_dev_client::native_session::CLIENT_SUPPORTED_CAPABILITIES,
        )
        .ok_or("capability selection")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_INVENTORY_CAPACITY_V1)
        );
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let source = store.current_session_at(admitted.game_session_id).await?.0;
        let fence = item_fence_of(source).ok_or("admitted item fence")?;
        admitted.continuity.connection_generation = fence.connection_generation.get();
        admitted.item_fence = Some(fence);
        // Capacity is read for a positioned actor that holds its Character lease.
        initialize_positioned_actor_with_lease(&owner, &deps).await?;
        let expected = owner
            .observe_inventory_capacity(admitted)
            .await
            .ok_or("admitted capacity")?;

        // This writer lock conflicts with discovery's EXCLUSIVE lock, but permits
        // the capacity SELECTs. Keep it held until after the first capacity read.
        let mut gate = h.pool.begin().await?;
        sqlx::query("LOCK TABLE game_durability_admission_account_guards IN ROW EXCLUSIVE MODE")
            .execute(&mut *gate)
            .await?;
        timeout(
            COMMAND_HOLDER_WINDOW,
            DurabilityRoot::with_background_holder(SharedSoulpitOwner.drive_soulpit(
                &owner, 0, false,
            )),
        )
        .await
        .map_err(|_| "empty Soulpit discovery held the capacity holder past the retry budget")?
        .map_err(debug)?;
        assert!(h.root.is_ready(), "discovery must return the holder before yielding");
        assert_eq!(owner.observe_inventory_capacity(admitted).await, Some(expected));
        gate.rollback().await?;

        let room = admit(&h, &deps, &evidence).await?;
        let fence = room.destination.item_fence();
        admitted.game_session_id = fence.game_session_id;
        admitted.continuity.connection_generation = fence.connection_generation.get();
        admitted.item_fence = Some(fence);
        admitted.runtime_actor = None;
        let expected = owner
            .observe_inventory_capacity(admitted)
            .await
            .ok_or("Soulpit capacity")?;

        // Gate the real encounter writer at its transaction lock.
        let mut gate = h.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:soulpit:'||encode($1,'hex'),0))")
            .bind(room.handoff_id.as_slice())
            .execute(&mut *gate)
            .await?;
        let mut write = Box::pin(h.root.advance_soulpit(
            &authority,
            &h.node,
            SoulpitStepRequest {
                handoff_id: room.handoff_id,
                occurrence: id(150),
                runtime_scope: fence.runtime_scope,
                scope_ownership_generation: fence.scope_ownership_generation,
                expected_revision: 0,
                now_micros: SPAWN_DELAY_MICROS,
                action: SoulpitAction::Advance,
                survivors: vec![room.destination],
            },
        ));
        poll_fn(|cx| {
            assert!(write.as_mut().poll(cx).is_pending());
            assert!(!h.root.is_ready(), "the Soulpit write must own the holder");
            Poll::Ready(())
        })
        .await;
        tokio::select! {
            result = &mut write => return Err(format!("gated Soulpit write ended: {result:?}").into()),
            result = timeout(COMMAND_HOLDER_WINDOW, owner.observe_inventory_capacity(admitted)) => {
                assert_eq!(result?, None, "capacity must give up within the retry budget");
            }
        }
        let mut capacity = Box::pin(owner.observe_inventory_capacity(admitted));
        poll_fn(|cx| {
            assert!(capacity.as_mut().poll(cx).is_pending(), "capacity must wait for the write");
            Poll::Ready(())
        })
        .await;
        let (written, observed) = timeout(COMMAND_HOLDER_WINDOW, async {
            gate.rollback().await?;
            Ok::<_, sqlx::Error>(tokio::join!(&mut write, &mut capacity))
        })
        .await??;
        assert_eq!(written.map_err(debug)?.revision, 1);
        assert_eq!(observed, Some(expected));
        drop(capacity);
        drop(write);
        drop(owner);
        drop(authority);
        drop(seal);
        drop(store);
        drop(evidence);
        h.cleanup().await
    })
}
