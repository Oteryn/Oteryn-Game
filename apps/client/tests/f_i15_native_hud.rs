use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{self as wire, actor_spell, item_view};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPABILITIES: &[u32] = &[4, 6, 12];
// Domain payloads recorded from the PostgreSQL dispatch equip, combat and expiry
// exercise at cb75fecacb0fce140a1d111804f3f0ad32fe6ff5. The handshake below
// supplies the transport framing and domain revisions for replay.
const EQUIPPED: &[u8] = &[
    0x0a, 0x08, 0x08, 0x01, 0x10, 0xef, 0x80, 0x01, 0x18, 0x01, 0x1a, 0x0c, 0x08, 0x08, 0x12, 0x08,
    0x08, 0x02, 0x10, 0xa7, 0x8e, 0x01, 0x18, 0x01,
];
const EXPIRED: &[u8] = &[0x0a, 0x08, 0x08, 0x01, 0x10, 0xef, 0x80, 0x01, 0x18, 0x01];
const BEFORE_HIT: &[u8] = &[
    0x08, 0xe8, 0x07, 0x10, 0xe8, 0x07, 0x18, 0x66, 0x20, 0x66, 0x28, 0x64,
];
const SHIELDED_HITS: &[(u32, u32, &[u8])] = &[
    (
        1000,
        92,
        &[
            0x08, 0xe8, 0x07, 0x10, 0xe8, 0x07, 0x18, 0x5c, 0x20, 0x66, 0x28, 0x64,
        ],
    ),
    (
        998,
        89,
        &[
            0x08, 0xe6, 0x07, 0x10, 0xe8, 0x07, 0x18, 0x59, 0x20, 0x66, 0x28, 0x64,
        ],
    ),
    (
        993,
        89,
        &[
            0x08, 0xe1, 0x07, 0x10, 0xe8, 0x07, 0x18, 0x59, 0x20, 0x66, 0x28, 0x64,
        ],
    ),
    (
        992,
        1,
        &[
            0x08, 0xe0, 0x07, 0x10, 0xe8, 0x07, 0x18, 0x01, 0x20, 0x66, 0x28, 0x64,
        ],
    ),
    (
        991,
        1,
        &[
            0x08, 0xdf, 0x07, 0x10, 0xe8, 0x07, 0x18, 0x01, 0x20, 0x66, 0x28, 0x64,
        ],
    ),
];
const EXPOSED_HIT: &[u8] = &[
    0x08, 0xda, 0x07, 0x10, 0xe8, 0x07, 0x18, 0x01, 0x20, 0x66, 0x28, 0x64,
];
const ACTIVE_REFERENCE: u32 = 18_215;

#[test]
fn recorded_energy_ring_equip_damage_and_expiry_converge_in_the_native_hud() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "I15 native HUD replay panicked")?
}

async fn replay() -> Result<(), Error> {
    let (connection, mut peer) = tokio::io::duplex(64 * 1024);
    let (remote, session) = tokio::join!(
        send_join(&mut peer),
        Session::admit(
            connection,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"i15-native-replay",
                client_build_id: "i15-native-replay",
                supported_capabilities: CAPABILITIES,
                deadline: Duration::from_secs(5),
            }
        ),
    );
    remote?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    wait_hud(&mut view, &link, None, (1000, 102)).await?;
    send(
        &mut peer,
        5,
        item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
        1,
        EQUIPPED,
    )
    .await?;
    wait_hud(&mut view, &link, Some(ACTIVE_REFERENCE), (1000, 102)).await?;
    let mut sequence = 6;
    let mut vitals_revision = 1;
    for &(hp, mp, packet) in SHIELDED_HITS {
        send(
            &mut peer,
            sequence,
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            vitals_revision,
            packet,
        )
        .await?;
        wait_hud(&mut view, &link, Some(ACTIVE_REFERENCE), (hp, mp)).await?;
        sequence += 1;
        vitals_revision += 1;
    }
    send(
        &mut peer,
        sequence,
        item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
        2,
        EXPIRED,
    )
    .await?;
    wait_hud(&mut view, &link, None, (991, 1)).await?;
    send(
        &mut peer,
        sequence + 1,
        actor_spell::STATE_DOMAIN_ACTOR_VITALS,
        vitals_revision,
        EXPOSED_HIT,
    )
    .await?;
    wait_hud(&mut view, &link, None, (986, 1)).await?;

    drop(peer);
    tokio::time::timeout(Duration::from_secs(5), task).await??;
    Ok(())
}

async fn wait_hud(
    view: &mut PlayView,
    link: &PlayLink,
    ring: Option<u32>,
    (hp, mp): (u32, u32),
) -> Result<(), Error> {
    let resource = format!("HP {hp}/1000   MP {mp}/102");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            view.tick(link)
                .map_err(|error| format!("HUD tick: {error:?}"))?;
            let slot = link
                .equipment_slots()
                .into_iter()
                .find(|slot| {
                    slot.destination
                        == item_view::ItemMoveDestination::Equipment(item_view::EquipmentSlot::Ring)
                })
                .ok_or("native ring slot missing")?;
            let visible = slot.item.map(|item| item.item_definition_ref.get());
            if slot.available && visible == ring && view.hud_status().contains(&resource) {
                return Ok::<_, Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("HUD never showed ring {ring:?} with {resource}"))??;
    Ok(())
}

async fn send(
    peer: &mut DuplexStream,
    sequence: u64,
    domain: u32,
    base: u64,
    payload: &[u8],
) -> Result<(), Error> {
    let frame = wire::encode_state_delta(1, sequence, domain, base, base + 1, 1, payload)?;
    write_frame(peer, &frame).await?;
    Ok(())
}

async fn send_join(peer: &mut DuplexStream) -> Result<(), Error> {
    read_frame(peer).await?;
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(1))?,
        world_id: wire::WorldId::decode(&id(2))?,
        channel_id: wire::ChannelId::decode(&id(3))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: CAPABILITIES,
    })?;
    write_frame(peer, &accepted).await?;
    use wire::world_spatial::{ActorPosition, StepDirection};
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_item_handles,
    };
    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let own_identity = id(4);
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity,
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                position,
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("world snapshot: {error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (
            1,
            SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            spatial.as_slice(),
        ),
        (2, 1, overlay.as_slice()),
        (actor_spell::STATE_DOMAIN_ACTOR_VITALS, 1, BEFORE_HIT),
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, 1, EXPIRED),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 4, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}
