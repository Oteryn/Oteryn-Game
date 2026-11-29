use super::fixture::{Harness, debug, id};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, MessageType, MovementLocalPosition, NodeId,
    decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
use crate::map::facts::ItemDefinition;
use crate::map::overlay::{TilePos, map_revision};
use crate::map::view::{MapFacts, placement_key};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
    decode_use_result, encode_item_use_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn rotate_item_holder_busy_returns_typed_busy_and_keeps_session() -> TestResult {
    rotate_case(true)
}

#[test]
fn rotate_item_succeeds_when_holder_free() -> TestResult {
    rotate_case(false)
}

fn rotate_case(busy: bool) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "rotate_item", true, false).await?;
        let result = exercise(&h, busy).await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    })
}

async fn exercise(h: &Harness, busy: bool) -> TestResult {
    prepare_current_session(h).await?;
    seed_main_backpack(h, &[]).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let (content, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        admitted.world_id,
        None,
    );
    let active = content.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let chair = "oteryn:item.tibia.i2358";
    let rotated = "oteryn:item.tibia.i2359";
    let chair_id = reference(chair).ok_or("chair definition")?.get() - 1;
    let (bytes, pins) = bundle_with_item_ids(
        (chair, chair_id),
        (
            rotated,
            reference(rotated).ok_or("rotated definition")?.get() - 1,
        ),
    );
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let start = TilePos {
        x: 7,
        y: 0,
        floor: -7,
    };
    let world = boot(
        &bytes,
        &BootPins {
            map_revision: map_revision(&base),
            bundle: pins,
            start,
        },
        admitted.world_id,
        admitted.channel_id,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile?,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        ChannelContentPin::from_activation(
            admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            start,
        ),
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: start.0,
                y: start.1,
                floor: start.2,
            },
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15])
            .ok_or("USE capabilities")?;

    let pos = TilePos {
        x: 6,
        y: 0,
        floor: -7,
    };
    let key = placement_key(pos, 1).ok_or("chair placement")?;
    let placement = [base.digest().as_slice(), &key.to_be_bytes()].concat();
    let rotate = encode_item_use_intent(&UseIntent {
        target: UseTarget::WorldObject(WorldObjectTarget {
            placement,
            expected_revision: 0,
        }),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let state = || -> TestResult<_> {
        Ok((
            world.facts().object_revision(key),
            world
                .facts()
                .base_entry(pos, 1, chair_id)
                .ok_or("chair")?
                .appearance_id,
        ))
    };
    let before = (0, 2358);
    assert_eq!(state()?, before);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async move {
        let mut command_id = admitted.continuity.next_command_id;
        if busy {
            // Wait for a reply before taking the holder, so connection setup has finished.
            let (status, _) = command(&mut client, admitted, command_id, u32::MAX, &[]).await?;
            assert_eq!(status, CommandStatus::Rejected);
            command_id += 1;
            let holder = h.root.try_issue_semantic_pass()?;
            let reply = tokio::time::timeout(
                Duration::from_secs(3),
                command(
                    &mut client,
                    admitted,
                    command_id,
                    COMMAND_TYPE_USE_INTENT,
                    &rotate,
                ),
            )
            .await
            .map_err(|_| "busy Rotate did not return a typed reply before the deadline")??;
            assert_eq!(reply.0, CommandStatus::Accepted);
            assert_eq!(
                decode_use_result(&reply.1).map_err(debug)?,
                UseDisposition::Exhausted
            );
            assert_eq!(state()?, before);
            drop(holder);
            h.root.await_ready().await?;
            command_id += 1;
        }
        let (status, payload) = command(
            &mut client,
            admitted,
            command_id,
            COMMAND_TYPE_USE_INTENT,
            &rotate,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(state()?, (1, 2359));
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(command_id + 1)
    };
    let (end, next) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(serving, driving)
    })
    .await?;
    let next = next?;
    let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
        return Err(format!("unexpected connection end: {end:?}").into());
    };
    assert_eq!(current.game_session_id, admitted.game_session_id);
    assert_eq!(current.continuity.next_command_id, next);
    eprintln!("POSTGRES_CASE_COMPLETED rotate_item holder_busy={busy}");
    Ok(())
}

async fn command(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command_id);
            assert_eq!(
                envelope.connection_generation(),
                admitted.continuity.connection_generation
            );
            return Ok((reply.status, reply.payload.to_vec()));
        }
    }
}
