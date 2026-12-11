use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, training_world_fixture as world};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_fence_of,
    spell_premium_coordinator::purchase_fixture,
};
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_MULTI_OFFLINE_TRAINING_V1, COMMAND_TYPE_USE_INTENT, UseDisposition,
    WorldObjectTarget, decode_use_result_with_gate, encode_use_intent,
};
use std::time::Duration;

#[test]
fn multi_offline_training_statue_use_opens_picker_without_logging_out() -> TestResult {
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "multi-offline-training scenario panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "multi_offline_training", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = generation.active().ok_or("active generation")?;
        let index = active
            .native_gameplay()
            .and_then(|native| native.item_index())
            .ok_or("item index")?;
        let world =
            world::training_world(index, deps.admitted, [1, 1], 0, "oteryn:item.tibia.i52963")?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                active.identity().server_artifact_digest(),
                active.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                (1, 0, 7),
            ),
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);

        let (premium, expire_premium) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.premium_coordinator = Some(&premium);
        deps.initialize(&owner).await;

        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(h.root.clone())
                .current_session(admitted.game_session_id)
                .await?,
        );
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
        owner.admit_loop_training(&mut admitted).await;
        let offers = owner.offered_capabilities();
        let requested = [
            4,
            6,
            11,
            15,
            18,
            21,
            54,
            604,
            CAPABILITY_MULTI_OFFLINE_TRAINING_V1,
        ];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(offers, &requested).ok_or("selection")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_MULTI_OFFLINE_TRAINING_V1)
        );
        // Use the same digest, base ordinal and revision that the map view publishes.
        let map = owner.bundle_map().ok_or("bundle map")?;
        let key = placement_key(
            TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
            1,
        )
        .ok_or("statue placement")?;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        };
        let payload = encode_use_intent(&target).map_err(debug)?;
        let mut stale = target;
        stale.expected_revision += 1;
        let stale = encode_use_intent(&stale).map_err(debug)?;

        drive(&owner, &mut admitted, async |peer| {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO game_character_pvp_state(character_id, world_id, pz_block_until)
                 VALUES(encode($1,'hex')::uuid, encode($2,'hex')::uuid, clock_timestamp()+interval '1 minute')
                 ON CONFLICT (character_id) DO UPDATE SET pz_block_until=EXCLUDED.pz_block_until",
            ).bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            let reply = peer.send(peer.next, COMMAND_TYPE_USE_INTENT, &payload).await?;
            assert_eq!(decode_use_result_with_gate(&reply).map_err(debug)?.0, UseDisposition::PzBlocked);
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            sqlx::query("UPDATE game_character_pvp_state SET pz_block_until=NULL WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            // The fixture clears the PvP lock in both the durable row and the live owner.
            *crate::gameplay_transport::pvp_live::lock_mut(
                &mut *owner.states.spell_states.lock().await,
                deps.actor,
                deps.admitted.game_session_id,
            ) = Default::default();
            let reply = peer.send(peer.next, COMMAND_TYPE_USE_INTENT, &stale).await?;
            assert_ne!(decode_use_result_with_gate(&reply).map_err(debug)?.0, UseDisposition::MultiOfflineTraining);
            let reply = peer.send(peer.next, COMMAND_TYPE_USE_INTENT, &payload).await?;
            assert_eq!(decode_use_result_with_gate(&reply).map_err(debug)?.0, UseDisposition::MultiOfflineTraining);
            let still_active: (i16, i64) = sqlx::query_as(
                "SELECT session_state,(SELECT count(*) FROM game_character_training_markers WHERE cause='logout') FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
            ).bind(id(50).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(still_active, (2, 0));
            expire_premium();
            let reply = peer.send(peer.next, COMMAND_TYPE_USE_INTENT, &payload).await?;
            assert_eq!(decode_use_result_with_gate(&reply).map_err(debug)?.0, UseDisposition::RequirementNotMet);
            eprintln!("PG_MARKER N13 statue_use_kept_session_active");
            Ok(())
        }).await?;

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn drive(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    commands: impl AsyncFnOnce(&mut super::admitted_wire_fixtures::Peer) -> TestResult,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            result = super::admitted_wire_fixtures::drive(owner, admitted, commands) => result,
            result = super::item_craft_fixtures::maintain_ready(owner) => result,
        }
    })
    .await?
}
