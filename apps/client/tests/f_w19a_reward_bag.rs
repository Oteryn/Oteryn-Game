//! Replay a reward bag USE and its inventory/container replacements through the client.
use std::time::Duration;

use oteryn_client::combat_input::PlayCommand;
use oteryn_client::play::{play_channel, run_session};
use oteryn_client_runtime::world_interaction::{Action, Command, Target};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, ItemEntry, Session, read_frame, write_frame};
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPS: &[u32] = &[4, 6, 12, 14, 15];

// Fixed domain payloads for backpack handle 1, bag handle 2 and prize handle 3.
const BAG_INVENTORY: &[u8] = &[
    0xa, 0x7, 0x8, 0x1, 0x10, 0xa6, 0x16, 0x18, 0x1, 0x12, 0x7, 0x8, 0x2, 0x10, 0x8d, 0x5e, 0x18,
    0x1,
];
const BAG_CONTAINER: &[u8] = &[
    0xa, 0xd, 0x10, 0x1, 0x20, 0x14, 0x2a, 0x7, 0x8, 0x2, 0x10, 0x8d, 0x5e, 0x18, 0x1,
];
const REWARD_INVENTORY: &[u8] = &[
    0xa, 0x7, 0x8, 0x1, 0x10, 0xa6, 0x16, 0x18, 0x1, 0x12, 0x7, 0x8, 0x3, 0x10, 0xe3, 0x17, 0x18,
    0x11,
];
const REWARD_CONTAINER: &[u8] = &[
    0xa, 0xd, 0x10, 0x1, 0x20, 0x14, 0x2a, 0x7, 0x8, 0x3, 0x10, 0xe3, 0x17, 0x18, 0x11,
];

#[test]
fn reward_bag_reply_shows_completion_and_new_items() -> TestResult {
    replay(true)
}

#[test]
fn full_reward_bag_reply_preserves_the_selectable_bag() -> TestResult {
    replay(false)
}

fn replay(committed: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), play(committed)).await?
                })
        })?
        .join()
        .map_err(|_| "reward bag replay panicked")?
}

fn id(seed: u8) -> [u8; 16] {
    let mut id = [seed; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn entry(handle: u64, definition: u32, count: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: count.try_into()?,
        sub_type: 0,
        appearance_id: 0,
    })
}

async fn peer(mut stream: DuplexStream, committed: bool) -> TestResult {
    use wire::world_spatial_entities::*;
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
    let origin = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let actor = EntityRef {
        identity: id(4),
        generation: 1,
    };
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [1; 32],
        actor_position: origin,
        own_identity: actor.identity,
        entities: vec![WorldSpatialEntity {
            motion: None,
            display_name: None,
            entity: actor,
            position: origin,
            kind: EntityKind::Player,
            detail: EntityDetail::Actor {
                direction: wire::world_spatial::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (1, 2, spatial.as_slice()),
        (2, 1, overlay.as_slice()),
        (9, 1, BAG_INVENTORY),
        (11, 1, &[]),
        (14, 1, BAG_CONTAINER),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(&mut stream, &frame).await?;
    }

    let raw = read_frame(&mut stream).await?;
    let command = wire::decode_wire_envelope(&raw)?.client_command(1)?;
    assert_eq!((command.command_id, command.command_type), (1, 2));
    assert_eq!(command.payload, [0x12, 2, 8, 2]);

    let reply = if committed { [8, 1] } else { [8, 9] };
    write_frame(
        &mut stream,
        &wire::encode_command_result(1, 2, 1, wire::CommandStatus::Accepted, &reply)?,
    )
    .await?;
    if committed {
        write_frame(
            &mut stream,
            &wire::encode_state_delta(1, 3, 9, 1, 2, 1, REWARD_INVENTORY)?,
        )
        .await?;
        write_frame(
            &mut stream,
            &wire::encode_state_delta(1, 4, 14, 1, 2, 1, REWARD_CONTAINER)?,
        )
        .await?;
    }
    assert_eq!(
        tokio::io::AsyncReadExt::read(&mut stream, &mut [0]).await?,
        0
    );
    Ok(())
}

async fn play(committed: bool) -> TestResult {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(peer(server, committed));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"reward-bag-replay",
            client_build_id: "reward-bag-test",
            supported_capabilities: CAPS,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    let (link, _, outbox) = play_channel();
    let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
    let running = tokio::spawn(run_session(session, receiver, outbox));
    let bag = entry(2, 12045, 1)?;
    while !link.inventory_panel().rows().contains(&bag) {
        tokio::task::yield_now().await;
    }
    assert!(link.inventory_select(bag.handle));
    commands.send(PlayCommand::WorldContext(Command {
        target: Target::Item(bag.handle),
        action: Action::Use,
        selection: None,
    }))?;
    while link.world_context_feedback().is_none() {
        tokio::task::yield_now().await;
    }
    if committed {
        assert_eq!(
            link.world_context_feedback().as_deref(),
            Some("Use: completed")
        );
        let prize = entry(3, 3043, 17)?;
        while !link.inventory_panel().rows().contains(&prize)
            || link.container_panel().rows() != [prize]
        {
            tokio::task::yield_now().await;
        }
        assert_eq!(link.inventory_panel().selected_item(), None);
        assert!(!link.inventory_select(bag.handle));
    } else {
        assert_eq!(
            link.world_context_feedback().as_deref(),
            Some("Use: already full")
        );
        assert_eq!(link.inventory_panel().selected_item(), Some(bag));
        assert_eq!(link.container_panel().rows(), [bag]);
        assert!(link.inventory_select(bag.handle));
    }
    drop(commands);
    running.await?;
    peer.await??;
    Ok(())
}
