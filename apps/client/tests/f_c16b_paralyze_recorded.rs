use oteryn_client::play::{PlayEvent, PlayLink, PlayView, play_channel, run_session};
use oteryn_client_ui::condition_status::panel_text;
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};
use wire::actor_motion::ActorMotion;
use wire::item_view::{CharacterInventory, ItemEntry};
use wire::world_spatial::{ActorPosition, StepDirection};
use wire::world_spatial_entities::{
    EntityDetail, EntityFields, EntityKind, EntityLights, EntityRef, WorldSpatialEntitiesDelta,
    WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    encode_world_spatial_entities_delta_with_fields,
    encode_world_spatial_entities_snapshot_with_fields,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 13, 15, 25, 276, 502];
const LIMIT: Duration = Duration::from_secs(5);
const TARGET: EntityRef = EntityRef {
    identity: [8; 16],
    generation: 3,
};
// USE payload for inventory handle 2 and entity [8; 16], generation 3.
const USE: &[u8] = &[
    0x12, 2, 8, 2, 0x22, 20, 10, 16, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 16, 3,
];
// Crystal 201189f8 data/scripts/runes/paralyze_rune.lua:5 sets 6000 ms.
const PARALYZED: &[u8] = &[1, 14, 0, 0x70, 0x17, 0, 0, 0, 0, 0, 0];
const EXPIRED: &[u8] = &[0];

fn id(value: u8) -> [u8; 16] {
    let mut id = [value; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn own() -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: Some(ActorMotion::default()),
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: id(1),
            generation: 1,
        },
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::East,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

fn target(x: i32, duration: u32, revision: u64) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: Some(ActorMotion {
            translation_revision: revision,
            step_duration_ms: duration,
            ..ActorMotion::default()
        }),
        entity: TARGET,
        detail: EntityDetail::Actor {
            direction: StepDirection::East,
            appearance_ref: 2,
            health_percent: 100,
        },
        position: ActorPosition {
            x,
            ..own().position
        },
        ..own()
    }
}

fn inventory_entry(handle: u64, definition: u32) -> Result<ItemEntry, Error> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    })
}

async fn expect_command(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> Result<(), Error> {
    let bytes = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&bytes)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (id, kind, payload)
    );
    Ok(())
}

async fn recorded_peer(mut peer: DuplexStream) -> Result<(), Error> {
    read_frame(&mut peer).await?;
    write_frame(
        &mut peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(2))?,
            world_id: wire::WorldId::decode(&id(3))?,
            channel_id: wire::ChannelId::decode(&id(4))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let fields = EntityFields::selected(CAPS);
    let inventory = wire::item_view::encode_character_inventory(&CharacterInventory {
        main_backpack: Some(inventory_entry(1, 1)?),
        entries: vec![inventory_entry(2, 3165)?],
        equipment: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position: own().position,
            own_identity: own().entity.identity,
            entities: vec![own(), target(101, 0, 0)],
        },
        fields,
        &EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    // Actor motion requires the existing appearance dictionary for visible players.
    let mut looks = wire::appearance::Snapshot::decode(include_bytes!(
        "../../../crates/protocol-oteryn/tests/fixtures/appearance_snapshot_v1.bin"
    ))
    .map_err(|error| format!("{error:?}"))?;
    looks.catalogue.context.content_generation = [7; 32];
    let mut own_look = looks.bindings.first().ok_or("recorded outfit")?.clone();
    own_look.context = looks.catalogue.context;
    own_look.entity = own().entity;
    own_look.appearance_ref = 1;
    let other_look = wire::appearance::Binding {
        entity: TARGET,
        appearance_ref: 2,
        ..own_look.clone()
    };
    looks.bindings = vec![own_look, other_look];
    looks.high_water = 2;
    let appearance = looks.encode().map_err(|error| format!("{error:?}"))?;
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
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
            wire::DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            wire::DomainSnapshot {
                domain_id: 21,
                revision: 1,
                snapshot_type: 1,
                payload: &appearance,
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }
    expect_command(&mut peer, 1, 2, USE).await?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, 2, 1, wire::CommandStatus::Accepted, &[8, 1])?,
    )
    .await?;
    // The peer records both players being paralysed. The observer sees the
    // opponent's step duration and queries its own condition display.
    for (id, update, conditions) in [
        (2, target(102, 1250, 1), PARALYZED),
        (3, target(103, 250, 2), EXPIRED),
    ] {
        expect_command(&mut peer, id, 492, &[]).await?;
        let delta = encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: [7; 32],
                actor_position: own().position,
                enter: vec![],
                update: vec![update],
                leave: vec![],
            },
            fields,
            &EntityLights::new(),
        )
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, id * 2 - 1, 1, id - 1, id, 2, &delta)?,
        )
        .await?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, id * 2, id, wire::CommandStatus::Accepted, conditions)?,
        )
        .await?;
    }
    let mut closed = [0];
    assert_eq!(peer.read(&mut closed).await?, 0);
    Ok(())
}

async fn status_and_motion(
    link: &PlayLink,
    revision: u64,
    duration: u32,
    expected: &str,
) -> Result<(), Error> {
    link.condition_status_request();
    let mut received = false;
    tokio::time::timeout(LIMIT, async {
        loop {
            if let Some(PlayEvent::Pushed(pushed)) = link.poll()
                && let Some(entities) = pushed.entities
                && let Some(entity) = entities.iter().find(|entity| entity.entity == TARGET)
                && let Some(motion) = entity.motion
                && motion.translation_revision == revision
            {
                assert_eq!(motion.step_duration_ms, duration);
                received = true;
            }
            let panel = link.condition_status_panel();
            if received && !panel.pending && panel_text(&panel).contains(expected) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn recorded_paralyze_click_sends_exact_entity_and_condition_display_clears_at_expiry()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (client, server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async {
                    let result = recorded_peer(server).await;
                    if let Err(error) = &result {
                        eprintln!("Paralyze recording peer: {error}");
                    }
                    result
                });
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id(5))?,
                        admission_material: b"paralyze-recording",
                        client_build_id: "f-c16b",
                        supported_capabilities: CAPS,
                        deadline: LIMIT,
                    },
                )
                .await?;
                let entities = session.world_entities().ok_or("entity snapshot")?;
                let mut view = PlayView::from_join(session.join_snapshot())?
                    .with_entities(entities.others().copied().collect())?;
                let (link, commands, outbox) = play_channel();
                let runner = tokio::spawn(run_session(session, commands, outbox));
                tokio::time::timeout(LIMIT, async {
                    while !link.condition_status_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link.inventory_select(2.try_into()?));
                assert!(link.inventory_use_rune());
                view.primary_click(TileCoord::new(101, 200), &link)?;
                assert!(!link.use_with_armed());
                status_and_motion(&link, 1, 1250, "≪ Paralysed: 6s").await?;
                status_and_motion(&link, 2, 250, "No active conditions").await?;
                drop(link);
                tokio::time::timeout(LIMIT, runner).await??;
                tokio::time::timeout(LIMIT, peer).await???;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "recorded Paralyze test thread panicked")?
}
