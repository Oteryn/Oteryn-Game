//! Fixed House command payloads through Session and the native play loop.
use oteryn_client::play::{PlayEvent, PlayLink, play_channel, run_session};
use oteryn_client_ui::{house_furniture_rotation, house_podium};
use oteryn_protocol_oteryn::{
    self as wire, ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId,
    world_map::{
        self, MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewDelta,
        WorldMapViewSnapshot,
    },
    world_spatial::{self, ActorPosition, StepDirection},
    world_spatial_entities::{
        self as entities, EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot,
        WorldSpatialEntity,
    },
};
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};
use tokio::io::{AsyncReadExt, DuplexStream};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const WAIT: Duration = Duration::from_secs(10);
const CAPS: &[u32] = &[4, 6, 18, 49, 150, 445];
const ITEM_TEXT: &str = "01934f10-7c00-7004-805b-3b1122334404";
const ITEM: [u8; 16] = uuid(4);
type Exchange = (u32, &'static [u8], &'static [u8]);
const QUERY: &[u8] = &[0, 0, 0];
const ROTATE: &[u8] = &[
    1, 0, 1, 147, 79, 16, 124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, 5, 0, 0, 0, 0, 0, 0, 0, 1,
];
const CATALOGUE: &[u8] = &[
    0, 0, 0, 0, 1, 0, 1, 147, 79, 16, 124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, 5, 0, 0, 0, 0,
    0, 0, 0, 1, 5, b'C', b'h', b'a', b'i', b'r',
];
const PROJECTION: &[u8] = b"\x01\x01\x01\x02\x00\x00\x00\x00\x00\x00\x00\x07\x07citizen";
const SET: &[u8] = b"\x01\x93\x4f\x10\x7c\x00\x70\x04\x80\x5b\x3b\x11\x22\x33\x44\x04\x00\x00\x00\x00\x00\x00\x00\x07\x01\x03\x07citizen";
const SET_RESULT: &[u8] = b"\x00\x00\x00\x00\x00\x00\x00\x00\x08";
const REFRESHED: &[u8] = b"\x01\x01\x01\x03\x00\x00\x00\x00\x00\x00\x00\x08\x07citizen";

const fn uuid(last: u8) -> [u8; 16] {
    [
        1, 147, 79, 16, 124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, last,
    ]
}

fn tile(appearance_id: u16, variant_offset: u32) -> MapTile {
    MapTile {
        position: ActorPosition {
            x: 1,
            y: 0,
            floor: 0,
        },
        items: vec![MapItem {
            definition: MapDefinition::Item(NonZeroU32::MIN.saturating_add(variant_offset)),
            count: 1,
            sub_type: 0,
            origin: MapOrigin::Handle(NonZeroU64::MIN),
            appearance_id,
        }],
        more: false,
        ground_speed: 0,
    }
}

async fn replay(mut peer: DuplexStream) -> Result<()> {
    read_frame(&mut peer).await?;
    write_frame(
        &mut peer,
        &wire::encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&uuid(1))?,
            world_id: WorldId::decode(&uuid(2))?,
            channel_id: ChannelId::decode(&uuid(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let header = MapViewHeader {
        content_generation: [17; 32],
        bundle_digest: [34; 32],
        reset_epoch: 0,
        origin: ActorPosition {
            x: 0,
            y: 0,
            floor: 0,
        },
        first_visible_floor: 0,
    };
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &WorldSpatialEntitiesSnapshot {
            content_generation: header.content_generation,
            actor_position: header.origin,
            own_identity: ITEM,
            entities: vec![WorldSpatialEntity {
                entity: EntityRef {
                    identity: ITEM,
                    generation: 1,
                },
                kind: EntityKind::Player,
                position: header.origin,
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            }],
        },
    )
    .map_err(|error| format!("spatial snapshot: {error:?}"))?;
    use wire::item_view;
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(|error| format!("inventory snapshot: {error:?}"))?;
    let container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("container snapshot: {error:?}"))?;
    let snapshot = world_map::encode_world_map_snapshot(&WorldMapViewSnapshot {
        header,
        tiles: vec![tile(2358, 0)],
    })
    .map_err(|e| format!("map snapshot: {e:?}"))?;
    for frame in wire::encode_snapshot(
        1,
        1,
        40,
        &[
            DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: 1,
                snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                payload: &inventory,
            },
            DomainSnapshot {
                domain_id: item_view::STATE_DOMAIN_OPEN_CONTAINER,
                revision: 1,
                snapshot_type: item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                payload: &container,
            },
            DomainSnapshot {
                domain_id: world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                revision: 1,
                snapshot_type: world_map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                payload: &snapshot,
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }
    let exchanges: [Exchange; 5] = [
        (730, QUERY, CATALOGUE),
        (730, ROTATE, &[1, 8, 1]),
        (174, &ITEM, PROJECTION),
        (175, SET, SET_RESULT),
        (174, &ITEM, REFRESHED),
    ];
    let mut sequence = 40;
    for (id, (kind, payload, reply)) in (1..).zip(exchanges) {
        // Every ordinary command names the admitted GameSession `uuid(1)` (field 16).
        assert_eq!(
            read_frame(&mut peer).await?,
            wire::encode_client_command_for_session(
                1,
                &wire::ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload,
                },
                &uuid(1),
            )?
        );
        if id == 2 {
            let delta = world_map::encode_world_map_delta(
                &header,
                &WorldMapViewDelta {
                    header,
                    tiles: vec![tile(2359, 1)],
                    cleared: vec![],
                },
            )
            .map_err(|e| format!("map delta: {e:?}"))?;
            sequence += 1;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    sequence,
                    world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                    1,
                    2,
                    world_map::DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
                    &delta,
                )?,
            )
            .await?;
        }
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, sequence, id, wire::CommandStatus::Accepted, reply)?,
        )
        .await?;
    }
    let mut tail = [0];
    assert_eq!(peer.read(&mut tail).await?, 0);
    Ok(())
}

async fn until(condition: impl FnMut() -> bool) -> Result<()> {
    let mut condition = condition;
    tokio::time::timeout(WAIT, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

async fn map_art(link: &PlayLink) -> Result<MapItem> {
    Ok(tokio::time::timeout(WAIT, async {
        loop {
            if let Some(PlayEvent::Pushed(pushed)) = link.poll()
                && let Some(map) = pushed.map
                && let Some(item) = map.tiles.first().and_then(|tile| tile.items.first())
            {
                return *item;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?)
}

#[test]
fn f_w18_recorded_rotation_and_podium_refresh_reach_the_native_view() -> Result<()> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (client, peer) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(replay(peer));
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: CharacterId::decode(&ITEM)?,
                        admission_material: b"w18-recording",
                        client_build_id: "w18-recording",
                        supported_capabilities: CAPS,
                        deadline: WAIT,
                    },
                )
                .await?;
                let initial = session.world_map_snapshot().ok_or("initial map")?;
                assert_eq!(initial.tiles, [tile(2358, 0)]);
                let (link, commands, outbox) = play_channel();
                let live = tokio::spawn(run_session(session, commands, outbox));
                until(|| {
                    link.house_rotation_panel().selected && link.house_podium_panel().selected
                })
                .await?;
                link.house_rotation_open();
                until(|| link.house_rotation_panel().catalogue.is_some()).await?;
                link.house_rotation_edit("1".into());
                link.house_rotation_request(house_furniture_rotation::Intent::Rotate);
                until(|| !link.house_rotation_panel().pending).await?;
                assert!(link.house_rotation_panel().catalogue.is_none());
                assert_eq!(
                    link.house_rotation_panel().feedback,
                    "Furniture rotated. Refresh the list"
                );

                link.house_podium_edit(0, ITEM_TEXT.into());
                link.house_podium_request(house_podium::Intent::Refresh);
                until(|| link.house_podium_panel().revision == Some(7)).await?;
                assert!(link.house_podium_choose_display(1, 3));
                link.house_podium_request(house_podium::Intent::Set);
                until(|| link.house_podium_panel().revision == Some(8)).await?;
                link.house_podium_request(house_podium::Intent::Refresh);
                until(|| !link.house_podium_panel().pending).await?;
                let panel = link.house_podium_panel();
                assert_eq!(panel.revision, Some(8));
                assert_eq!(
                    panel.fields,
                    [ITEM_TEXT, "1", "3", "citizen"].map(str::to_owned)
                );
                assert!(panel.projection.contains("citizen"));
                assert!(panel.projection.contains("facing west"));
                assert_eq!(map_art(&link).await?, tile(2359, 1).items[0]);
                drop(link);
                tokio::time::timeout(WAIT, live).await??;
                tokio::time::timeout(WAIT, peer).await???;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "client playback thread panicked")?
}
