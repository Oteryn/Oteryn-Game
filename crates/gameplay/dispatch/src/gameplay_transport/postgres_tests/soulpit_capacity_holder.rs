use super::fixture::{Harness, debug};
use super::soulpit_shared_entry_fixtures::native;
use super::{TestResult, id};
use crate::domain::CharacterRevision;
use crate::domain::soulpit::SPAWN_DELAY_MICROS;
use crate::durability::DurabilityRoot;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::soulpit::{SoulpitAction, SoulpitStepRequest};
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::soulpit::SharedSoulpitOwner;
use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, ComposedFreshAdmission};
use oteryn_protocol_oteryn::activity_scope::decode_activity_scope;
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};
use std::future::{Future, poll_fn};
use std::num::NonZeroU32;
use std::task::Poll;
use tokio::time::timeout;

#[test]
fn soulpit_discovery_and_write_preserve_capacity_holder_budget_postgres() -> TestResult {
    native::client_entry(32, |owner, h, admitted, portal, core, _| {
        Box::pin(capacity_holder_budget(owner, h, admitted, portal, core))
    })
}

async fn capacity_holder_budget(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
    portal: WorldObjectTarget,
    core: NonZeroU32,
) -> TestResult {
    let capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::world_required_capabilities::offered_for_scope(
            true,
            owner.active_generation,
        ),
        oteryn_dev_client::native_session::CLIENT_SUPPORTED_CAPABILITIES,
    )
    .ok_or("capability selection")?;
    assert!(capabilities.contains(CAPABILITY_INVENTORY_CAPACITY_V1));
    admitted.continuity.selected_capabilities = capabilities;
    let source = admitted.item_fence.ok_or("admitted item fence")?;
    admitted.continuity.connection_generation = source.connection_generation.get();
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
        DurabilityRoot::with_background_holder(SharedSoulpitOwner.drive_soulpit(owner, 0, false)),
    )
    .await
    .map_err(|_| "empty Soulpit discovery held the capacity holder past the retry budget")?
    .map_err(debug)?;
    assert!(
        h.root.is_ready(),
        "discovery must return the holder before yielding"
    );
    assert_eq!(
        owner.observe_inventory_capacity(admitted).await,
        Some(expected)
    );
    gate.rollback().await?;

    // Enter through the production Soul Core use: the destination is then a live
    // actor of a real Instance runtime, which capacity is read for.
    let actor = admitted.runtime_actor.ok_or("source actor")?;
    let result = owner
        .dispatch_soulpit_items(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 1,
                item_fence: Some(source),
            },
            &UseIntent {
                target: UseTarget::ItemByDefinition(core),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Object(portal)),
                use_with_position: None,
            },
            None,
            None,
        )
        .await
        .map_err(|_| "Soulpit USE failed")?
        .ok_or("Soulpit USE not routed")?;
    assert_eq!(result.disposition, UseDisposition::Committed);
    let switch = owner
        .activity_runtimes
        .pending_switch(admitted)
        .map_err(|_| "read scope barrier")?
        .ok_or("source scope barrier")?;
    let handoff = decode_activity_scope(&switch.payload)
        .map_err(debug)?
        .handoff;
    let mut destination = switch.destination;
    destination.continuity.selected_capabilities = capabilities;
    let fence = destination.item_fence.ok_or("Instance item fence")?;
    assert!(matches!(
        fence.runtime_scope,
        RuntimeScopeRefV1::Instance { .. }
    ));
    let expected = owner
        .observe_inventory_capacity(destination)
        .await
        .ok_or("Soulpit capacity")?;
    let started = h
        .root
        .read_soulpit_encounter(
            owner.character,
            &h.node,
            handoff,
            fence.runtime_scope,
            fence.scope_ownership_generation,
        )
        .await
        .map_err(debug)?
        .ok_or("entered Soulpit encounter")?
        .encounter
        .snapshot()
        .started_at_micros;
    let revision: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
    let survivor = CurrentCharacterGameplayFence {
        character_id: fence.character_id,
        game_session_id: fence.game_session_id,
        connection_generation: fence.connection_generation,
        character_lease_generation: fence.character_lease_generation,
        runtime_scope: fence.runtime_scope,
        scope_ownership_generation: fence.scope_ownership_generation,
        expected_character_revision: CharacterRevision::new(revision.parse()?).map_err(debug)?,
    };

    // Gate the real encounter writer at its transaction lock.
    let mut gate = h.pool.begin().await?;
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('oteryn:soulpit:'||encode($1,'hex'),0))",
    )
    .bind(handoff.as_slice())
    .execute(&mut *gate)
    .await?;
    let mut write = Box::pin(h.root.advance_soulpit(
        owner.character,
        &h.node,
        SoulpitStepRequest {
            handoff_id: handoff,
            occurrence: id(150),
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_revision: 0,
            now_micros: started + SPAWN_DELAY_MICROS,
            action: SoulpitAction::Advance,
            survivors: vec![survivor],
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
        result = timeout(COMMAND_HOLDER_WINDOW, owner.observe_inventory_capacity(destination)) => {
            assert_eq!(result?, None, "capacity must give up within the retry budget");
        }
    }
    let mut capacity = Box::pin(owner.observe_inventory_capacity(destination));
    poll_fn(|cx| {
        assert!(
            capacity.as_mut().poll(cx).is_pending(),
            "capacity must wait for the write"
        );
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
    Ok(())
}
