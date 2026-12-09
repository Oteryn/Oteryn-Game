use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{self as wire, actor_spell, item_view};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPABILITIES: &[u32] = &[4, 6, 12];
const ACTIVE_REFERENCE: u32 = 18_215;

struct Recording {
    equipped: Vec<u8>,
    expired: Vec<u8>,
    before_hit: Vec<u8>,
    shielded_hits: Vec<(u32, u32, Vec<u8>)>,
    exposed_hit: Vec<u8>,
}

impl Recording {
    fn load() -> Result<Self, Error> {
        let dir =
            std::env::var_os("I15_CAPTURE_DIR").ok_or("I15 recording directory is required")?;
        let read = |name: &str| std::fs::read(std::path::Path::new(&dir).join(name));
        let hits = [(1000, 92), (998, 89), (993, 89), (992, 1), (991, 1)];
        let mut shielded_hits = Vec::new();
        for (hp, mp) in hits {
            shielded_hits.push((hp, mp, read(&format!("vitals-{hp}-{mp}.bin"))?));
        }
        Ok(Self {
            equipped: read("equipped.bin")?,
            expired: read("expired.bin")?,
            before_hit: read("vitals-1000-102.bin")?,
            shielded_hits,
            exposed_hit: read("vitals-986-1.bin")?,
        })
    }
}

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
    let recording = Recording::load()?;
    let (connection, mut peer) = tokio::io::duplex(64 * 1024);
    let (remote, session) = tokio::join!(
        send_join(&mut peer, &recording),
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
        &recording.equipped,
    )
    .await?;
    wait_hud(&mut view, &link, Some(ACTIVE_REFERENCE), (1000, 102)).await?;
    let mut sequence = 6;
    let mut vitals_revision = 1;
    for (hp, mp, packet) in &recording.shielded_hits {
        send(
            &mut peer,
            sequence,
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            vitals_revision,
            packet,
        )
        .await?;
        wait_hud(&mut view, &link, Some(ACTIVE_REFERENCE), (*hp, *mp)).await?;
        sequence += 1;
        vitals_revision += 1;
    }
    send(
        &mut peer,
        sequence,
        item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
        2,
        &recording.expired,
    )
    .await?;
    wait_hud(&mut view, &link, None, (991, 1)).await?;
    send(
        &mut peer,
        sequence + 1,
        actor_spell::STATE_DOMAIN_ACTOR_VITALS,
        vitals_revision,
        &recording.exposed_hit,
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

async fn send_join(peer: &mut DuplexStream, recording: &Recording) -> Result<(), Error> {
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
        (
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            1,
            recording.before_hit.as_slice(),
        ),
        (
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            1,
            recording.expired.as_slice(),
        ),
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
