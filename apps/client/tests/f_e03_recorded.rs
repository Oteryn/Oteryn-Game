//! Recorded inventory and USE payloads replayed through the native play session.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_session::{
    Admission, CharacterId, Session, read_frame, test_support::wire, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 11, 15, 18, 171];
const DEADLINE: Duration = Duration::from_secs(5);

// Domain 9 inventory payloads: backpack 2854, temporary converter 25719,
// 100 gold 3031, and an incompatible target 3030. The final payload replaces
// the gold and converter with one platinum 3035 and retains the wrong target.
const BEFORE: &[u8] = &[
    10, 7, 8, 1, 16, 166, 22, 24, 1, 18, 8, 8, 2, 16, 247, 200, 1, 24, 1, 18, 7, 8, 3, 16, 215, 23,
    24, 100, 18, 7, 8, 4, 16, 214, 23, 24, 1,
];
const AFTER: &[u8] = &[
    10, 7, 8, 1, 16, 166, 22, 24, 1, 18, 7, 8, 4, 16, 214, 23, 24, 1, 18, 7, 8, 5, 16, 219, 23, 24,
    1,
];
const REFUSED: &[u8] = &[8, 17];
const COMMITTED: &[u8] = &[8, 1];

fn id(seed: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, seed, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, seed,
    ]
}

async fn peer(mut stream: DuplexStream) -> Result<(), Error> {
    read_frame(&mut stream).await?;
    write_frame(
        &mut stream,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    use wire::world_spatial::{ActorPosition, StepDirection};
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    };
    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let actor = WorldSpatialEntity {
        entity: EntityRef {
            identity: id(5),
            generation: 1,
        },
        kind: EntityKind::Player,
        position,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        display_name: None,
        motion: None,
    };
    let spatial = wire::world_spatial_entities::encode_world_spatial_entities_snapshot(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: actor.entity.identity,
            entities: vec![actor],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    use wire::world_map::{MapViewHeader, WorldMapViewSnapshot, first_visible_floor_start};
    let map = wire::world_map::encode_world_map_snapshot(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin: position,
            first_visible_floor: first_visible_floor_start(position.floor),
        },
        tiles: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    let domains = [
        wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 2,
            payload: &spatial,
        },
        wire::DomainSnapshot {
            domain_id: 9,
            revision: 1,
            snapshot_type: 1,
            payload: BEFORE,
        },
        wire::DomainSnapshot {
            domain_id: 17,
            revision: 1,
            snapshot_type: 1,
            payload: &map,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(&mut stream, &frame).await?;
    }
    for (command_id, target, result) in [(1, 4, REFUSED), (2, 3, COMMITTED)] {
        let bytes = read_frame(&mut stream).await?;
        let envelope = wire::decode_wire_envelope(&bytes)?;
        let command = envelope.client_command(1)?;
        assert_eq!(
            (command.command_id, command.command_type),
            (command_id, wire::world_object::COMMAND_TYPE_USE_INTENT)
        );
        let intent = wire::world_object::decode_use_intent_target(CAPS, command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            intent.target,
            wire::world_object::UseTarget::Item(2.try_into()?)
        );
        assert_eq!(
            intent.use_with_map_item,
            Some(wire::world_object::MapUseTarget::Item(target.try_into()?))
        );
        write_frame(
            &mut stream,
            &wire::encode_command_result(
                1,
                command_id + 1,
                command_id,
                wire::CommandStatus::Accepted,
                result,
            )?,
        )
        .await?;
    }
    write_frame(
        &mut stream,
        &wire::encode_state_delta(1, 4, 9, 1, 2, 1, AFTER)?,
    )
    .await?;
    use tokio::io::AsyncReadExt;
    assert_eq!(stream.read(&mut [0]).await?, 0);
    Ok(())
}

async fn wait_for(mut ready: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !ready() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

fn target(link: &PlayLink, destination: u64) -> Result<(), Error> {
    assert!(link.inventory_select(2.try_into()?));
    assert!(link.inventory_use_with());
    assert!(link.inventory_select(destination.try_into()?));
    assert!(link.inventory_use_with());
    Ok(())
}

#[test]
fn recorded_converter_refusal_preserves_inventory_and_success_removes_the_depleted_tool()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(scenario)?
        .join()
        .map_err(|_| "native converter thread panicked")?
}

fn scenario() -> Result<(), Error> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        let (client, server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(peer(server));
        let session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(4))?,
                admission_material: b"converter-recording",
                client_build_id: "converter-test",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            },
        )
        .await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));
        wait_for(|| link.inventory_panel().rows().len() == 4).await?;
        let before = link.inventory_panel().rows();
        target(&link, 4)?;
        wait_for(|| {
            link.world_context_feedback().as_deref() != Some("Use with: waiting for server")
        })
        .await?;
        assert_eq!(
            link.world_context_feedback().as_deref(),
            Some("Use with: not possible")
        );
        assert_eq!(link.inventory_panel().rows(), before);
        target(&link, 3)?;
        wait_for(|| {
            link.world_context_feedback().as_deref() != Some("Use with: waiting for server")
        })
        .await?;
        assert_eq!(
            link.world_context_feedback().as_deref(),
            Some("Use with: completed")
        );
        wait_for(|| link.inventory_panel().rows().len() == 3).await?;
        let rows = link.inventory_panel().rows();
        let definitions: Vec<_> = rows
            .iter()
            .map(|row| (row.item_definition_ref.get(), row.count.get()))
            .collect();
        assert_eq!(definitions, [(2854, 1), (3030, 1), (3035, 1)]);
        assert!(!link.inventory_select(2.try_into()?));
        drop(link);
        tokio::time::timeout(DEADLINE, task).await??;
        tokio::time::timeout(DEADLINE, peer).await???;
        Ok::<(), Error>(())
    })??;
    Ok(())
}
