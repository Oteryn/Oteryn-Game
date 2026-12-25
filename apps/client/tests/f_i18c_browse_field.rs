use oteryn_client::play::{play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPS: &[u32] = &[4, 6, 12, 14, 18, 230];

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit_peer(peer: &mut DuplexStream) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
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
        encode_world_spatial_entities_snapshot_with_item_handles,
    };
    let actor_position = ActorPosition {
        x: 6,
        y: 0,
        floor: 7,
    };
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position,
            own_identity: id(4),
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: id(4),
                    generation: 1,
                },
                position: actor_position,
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let map = wire::world_map::encode_world_map_snapshot(&wire::world_map::WorldMapViewSnapshot {
        header: wire::world_map::MapViewHeader {
            content_generation: [0x11; 32],
            bundle_digest: [0x22; 32],
            reset_epoch: 0,
            origin: actor_position,
            first_visible_floor: 0,
        },
        tiles: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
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
                payload: &[],
            },
            wire::DomainSnapshot {
                domain_id: 14,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
            wire::DomainSnapshot {
                domain_id: 17,
                revision: 0,
                snapshot_type: 1,
                payload: &map,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

// Frozen domain 14 payloads captured from the protocol encoder.
const BEFORE_UP: &[u8] = &[
    10, 23, 16, 1, 32, 30, 42, 7, 8, 32, 16, 215, 23, 24, 1, 50, 8, 8, 14, 24, 14, 32, 30, 40, 31,
    10, 6, 8, 1, 16, 2, 32, 20,
];
const AFTER_UP: &[u8] = &[
    10, 23, 16, 1, 32, 30, 42, 7, 8, 32, 16, 215, 23, 24, 1, 50, 8, 8, 14, 24, 14, 32, 30, 40, 31,
    10, 156, 2, 8, 1, 16, 1, 32, 30, 42, 7, 8, 2, 16, 215, 23, 24, 1, 42, 7, 8, 3, 16, 215, 23, 24,
    1, 42, 7, 8, 4, 16, 215, 23, 24, 1, 42, 7, 8, 5, 16, 215, 23, 24, 1, 42, 7, 8, 6, 16, 215, 23,
    24, 1, 42, 7, 8, 7, 16, 215, 23, 24, 1, 42, 7, 8, 8, 16, 215, 23, 24, 1, 42, 7, 8, 9, 16, 215,
    23, 24, 1, 42, 7, 8, 10, 16, 215, 23, 24, 1, 42, 7, 8, 11, 16, 215, 23, 24, 1, 42, 7, 8, 12,
    16, 215, 23, 24, 1, 42, 7, 8, 13, 16, 215, 23, 24, 1, 42, 7, 8, 14, 16, 215, 23, 24, 1, 42, 7,
    8, 15, 16, 215, 23, 24, 1, 42, 7, 8, 16, 16, 215, 23, 24, 1, 42, 7, 8, 17, 16, 215, 23, 24, 1,
    42, 7, 8, 18, 16, 215, 23, 24, 1, 42, 7, 8, 19, 16, 215, 23, 24, 1, 42, 7, 8, 20, 16, 215, 23,
    24, 1, 42, 7, 8, 21, 16, 215, 23, 24, 1, 42, 7, 8, 22, 16, 215, 23, 24, 1, 42, 7, 8, 23, 16,
    215, 23, 24, 1, 42, 7, 8, 24, 16, 215, 23, 24, 1, 42, 7, 8, 25, 16, 215, 23, 24, 1, 42, 7, 8,
    26, 16, 215, 23, 24, 1, 42, 7, 8, 27, 16, 215, 23, 24, 1, 42, 7, 8, 28, 16, 215, 23, 24, 1, 42,
    7, 8, 29, 16, 215, 23, 24, 1, 42, 7, 8, 30, 16, 215, 23, 24, 1, 42, 7, 8, 31, 16, 215, 23, 24,
    1, 50, 6, 8, 14, 24, 14, 40, 31,
];

async fn replay() -> TestResult {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (admission, session) = tokio::join!(
        admit_peer(&mut peer),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"browse-up",
                client_build_id: "browse-up-test",
                supported_capabilities: CAPS,
                deadline: Duration::from_secs(5),
            }
        )
    );
    admission?;
    let (link, commands, outbox) = play_channel();
    let session_task = tokio::spawn(run_session(session?, commands, outbox));
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 2, 14, 1, 2, 1, BEFORE_UP)?,
    )
    .await?;
    let original = loop {
        let panel = link.browse_field_panel();
        if let [original, child] = panel.views.views.as_slice() {
            assert_eq!(original.browse.ok_or("scrolled field")?.index, 30);
            assert!(child.browse.is_none());
            assert!(link.browse_field_up_bound(child.view_id, child.container_handle));
            break original.clone();
        }
        tokio::task::yield_now().await;
    };
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (1, 21, &[26, 2, 8, 1][..])
    );
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, 3, 1, wire::CommandStatus::Accepted, &[8, 1])?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 4, 14, 2, 3, 1, AFTER_UP)?,
    )
    .await?;
    loop {
        let panel = link.browse_field_panel();
        if let [retained, replaced] = panel.views.views.as_slice()
            && let Some(page) = replaced.browse
        {
            assert_eq!(retained, &original);
            assert_eq!(replaced.view_id, 1);
            assert_eq!(replaced.container_handle, original.container_handle);
            assert_eq!(page.index, 0);
            assert_eq!(
                page.position,
                original.browse.ok_or("original field")?.position
            );
            assert_eq!(page.total, 31);
            assert_eq!(
                replaced
                    .entries
                    .iter()
                    .map(|entry| entry.handle.get())
                    .collect::<Vec<_>>(),
                (2..32).collect::<Vec<_>>()
            );
            assert!(!panel.pending);
            break;
        }
        tokio::task::yield_now().await;
    }
    drop(link);
    session_task.await?;
    Ok(())
}

#[test]
fn browse_up_replay_replaces_only_the_child_window_and_keeps_the_original_page() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(Duration::from_secs(8), replay()).await? })
        })?
        .join()
        .map_err(|_| "browse Up replay panicked")?
}
