//! Frozen command 168 replies and domain 14 order delta through Session and PlayLink.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::container_sort::Intent;
use oteryn_protocol_oteryn::{self as wire, item_view, world_spatial_entities as spatial};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 12, 14, 146];
const TIMEOUT: Duration = Duration::from_secs(5);
// These frames are frozen output from the protocol-oteryn encoders. Each command ends with
// field 16, the admitted GameSession id `id(1)` that `admit_peer` accepts.
const FIRST_SORT: &[u8] = &[
    8, 7, 16, 1, 34, 30, 8, 1, 16, 168, 1, 34, 4, 0, 4, 0, 0, 130, 1, 16, 1, 1, 1, 1, 1, 1, 112, 1,
    128, 1, 1, 1, 1, 1, 1, 1,
];
const NEXT_SORT: &[u8] = &[
    8, 7, 16, 1, 34, 30, 8, 2, 16, 168, 1, 34, 4, 0, 4, 0, 0, 130, 1, 16, 1, 1, 1, 1, 1, 1, 112, 1,
    128, 1, 1, 1, 1, 1, 1, 1,
];
const REFUSED: &[u8] = &[8, 8, 16, 1, 24, 2, 34, 7, 8, 1, 16, 2, 42, 1, 2];
const ACCEPTED: &[u8] = &[8, 8, 16, 1, 24, 3, 34, 7, 8, 2, 16, 1, 42, 1, 1];
// Container 10, capacity 20, entries 12 (1 item) then 11 (9 items).
const ORDER_DELTA: &[u8] = &[
    8, 9, 16, 1, 24, 4, 34, 34, 8, 14, 16, 1, 24, 2, 32, 1, 42, 24, 10, 22, 16, 10, 32, 20, 42, 7,
    8, 12, 16, 215, 23, 24, 1, 42, 7, 8, 11, 16, 215, 23, 24, 9,
];

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admit_peer(peer: &mut DuplexStream) -> Result<(), Error> {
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
    let position = wire::world_spatial::ActorPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let identity = id(4);
    let actor = spatial::encode_world_spatial_entities_snapshot_with_item_handles(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity: identity,
            entities: vec![spatial::WorldSpatialEntity {
                entity: spatial::EntityRef {
                    identity,
                    generation: 1,
                },
                kind: spatial::EntityKind::Player,
                position,
                detail: spatial::EntityDetail::Actor {
                    direction: oteryn_session::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory::default(),
        true,
    )
    .map_err(|error| format!("{error:?}"))?;
    let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    // The initial projection has the same identities and counts in reverse order.
    let initial = [
        10, 22, 16, 10, 32, 20, 42, 7, 8, 11, 16, 215, 23, 24, 9, 42, 7, 8, 12, 16, 215, 23, 24, 1,
    ];
    let domains = [
        (1, 2, actor.as_slice()),
        (2, 1, overlay.as_slice()),
        (9, 1, inventory.as_slice()),
        (11, 1, corpse.as_slice()),
        (14, 1, initial.as_slice()),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn row_handles(link: &PlayLink) -> Vec<u64> {
    link.container_panel()
        .rows()
        .iter()
        .map(|row| row.handle.get())
        .collect()
}

async fn until(mut condition: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(TIMEOUT, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn recorded_sort_refusal_preserves_rows_and_acceptance_applies_order_delta() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (client, mut peer) = tokio::io::duplex(64 * 1024);
                    let (session, admission) = tokio::join!(
                        Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: wire::CharacterId::decode(&id(4))?,
                                admission_material: b"container-sort-recording",
                                client_build_id: "container-sort-test",
                                supported_capabilities: CAPS,
                                deadline: TIMEOUT,
                            }
                        ),
                        admit_peer(&mut peer),
                    );
                    admission?;
                    let (link, commands, outbox) = play_channel();
                    let task = tokio::spawn(run_session(session?, commands, outbox));
                    until(|| {
                        link.container_sort_panel().selected && row_handles(&link) == [11, 12]
                    })
                    .await?;
                    for (index, value) in ["0", "4", "0", "0"].into_iter().enumerate() {
                        link.container_sort_edit(index, value.into());
                    }
                    link.container_sort_request(Intent::Sort);
                    assert!(link.container_sort_panel().pending);
                    assert_eq!(
                        tokio::time::timeout(TIMEOUT, read_frame(&mut peer)).await??,
                        FIRST_SORT
                    );
                    write_frame(&mut peer, REFUSED).await?;
                    until(|| !link.container_sort_panel().pending).await?;
                    assert_eq!(
                        link.container_sort_panel().feedback,
                        "The server refused the container sort"
                    );
                    assert_eq!(row_handles(&link), [11, 12]);

                    link.container_sort_request(Intent::Sort);
                    assert!(link.container_sort_panel().pending);
                    assert_eq!(
                        tokio::time::timeout(TIMEOUT, read_frame(&mut peer)).await??,
                        NEXT_SORT
                    );
                    write_frame(&mut peer, ACCEPTED).await?;
                    until(|| !link.container_sort_panel().pending).await?;
                    assert_eq!(link.container_sort_panel().feedback, "Sort accepted");
                    assert_eq!(row_handles(&link), [11, 12]);
                    write_frame(&mut peer, ORDER_DELTA).await?;
                    until(|| row_handles(&link) == [12, 11]).await?;
                    assert_eq!(
                        link.container_panel()
                            .rows()
                            .iter()
                            .map(|row| row.count.get())
                            .collect::<Vec<_>>(),
                        [1, 9]
                    );

                    drop(link);
                    tokio::time::timeout(TIMEOUT, task).await??;
                    Ok::<(), Error>(())
                })
        })?
        .join()
        .map_err(|_| "container sort client thread panicked")?
}
