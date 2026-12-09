//! Replays admitted map packets and a targeted rune refusal through the live client.
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEvent, PlayView, play_channel};
use oteryn_client_runtime::world_interaction::{Action, Command, Response, Selection, Target};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, AppliedDelta, Session, SessionEvent, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use tokio::io::DuplexStream;
use wire::world_map::{
    DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1, MapItem, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW,
    WorldMapViewSnapshot, decode_world_map_snapshot,
};
use wire::world_spatial::ActorPosition;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[4, 6, 11, 15, 18, 22];
const TARGET: ActorPosition = ActorPosition {
    x: 101,
    y: 100,
    floor: 7,
};

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit_peer(
    peer: &mut DuplexStream,
    map: &[u8],
    origin: ActorPosition,
    content: [u8; 32],
) -> Result<(), Error> {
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
    use wire::item_view::{
        CharacterInventory, OpenContainer, encode_character_inventory, encode_open_container,
    };
    use wire::world_spatial_entities::{
        EntityFields, WorldSpatialEntitiesSnapshot,
        encode_world_spatial_entities_snapshot_with_fields,
    };
    let inventory = encode_character_inventory(&CharacterInventory::default())
        .map_err(|error| format!("{error:?}"))?;
    let container =
        encode_open_container(&OpenContainer::default()).map_err(|error| format!("{error:?}"))?;
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: content,
            actor_position: origin,
            own_identity: id(5),
            entities: vec![wire::world_spatial_entities::WorldSpatialEntity {
                motion: None,
                ..own_motion(origin, 0).entity
            }],
        },
        EntityFields::selected(CAPS),
        &Default::default(),
    )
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
                payload: &inventory,
            },
            wire::DomainSnapshot {
                domain_id: 11,
                revision: 1,
                snapshot_type: 1,
                payload: &container,
            },
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
                revision: 1,
                snapshot_type: 1,
                payload: map,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn map_stack(map: &WorldMapViewSnapshot) -> Result<&[MapItem], Error> {
    map.tiles
        .iter()
        .find(|tile| tile.position == TARGET)
        .map(|tile| tile.items.as_slice())
        .ok_or_else(|| "recorded target tile missing".into())
}

fn own_motion(origin: ActorPosition, east_ms: u32) -> oteryn_session::VisibleAppearance {
    use wire::world_spatial_entities::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
    oteryn_session::VisibleAppearance {
        entity: WorldSpatialEntity {
            motion: Some(wire::actor_motion::ActorMotion {
                prewalk_ms: [0, east_ms, 0, 0, 0, 0, 0, 0],
                ..Default::default()
            }),
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: id(5),
                generation: 1,
            },
            position: origin,
            detail: EntityDetail::Actor {
                direction: wire::world_spatial::StepDirection::East,
                appearance_ref: 0,
                health_percent: 100,
            },
        },
        look: None,
        light: None,
        forge_stacks: None,
    }
}

async fn replay_variant(
    snapshot: &[u8],
    placement: &[u8],
    removal: &[u8],
    refusal: &[u8],
    appearance: u16,
    source: NonZeroU32,
) -> Result<Vec<u8>, Error> {
    let baseline = decode_world_map_snapshot(snapshot).map_err(|error| format!("{error:?}"))?;
    let origin = baseline.header.origin;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let ((), mut session) = tokio::try_join!(
        admit_peer(
            &mut peer,
            snapshot,
            origin,
            baseline.header.content_generation
        ),
        async {
            Ok::<_, Error>(
                Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id(4))?,
                        admission_material: b"barrier-client-replay",
                        client_build_id: "barrier-client-replay",
                        supported_capabilities: CAPS,
                        deadline: Duration::from_secs(5),
                    },
                )
                .await?,
            )
        },
    )?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, _commands, outbox) = play_channel();
    let base = session.world_map_snapshot().ok_or("admitted map")?;
    let base_stack = map_stack(&base)?;
    assert_eq!(base_stack.len(), 1);
    outbox.push(vec![SessionEvent::WorldMapSnapshot(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: base.clone(),
    })]);
    let Some(PlayEvent::Pushed(mut pushed)) = link.poll() else {
        return Err("play feature dropped the initial map".into());
    };
    pushed.own_identity = Some(id(5));
    pushed.appearances = Some(vec![own_motion(origin, 500)]);
    view.apply_pushed(&pushed)?;
    let base_sprites = view.scene().sprites().len();
    let command = Command {
        target: Target::Position(TARGET),
        action: Action::UseDefinitionOn(source),
        selection: Some(Selection {
            position: TARGET,
            binding: Some((
                base.header.content_generation,
                base.header.bundle_digest,
                base.header.reset_epoch,
            )),
        }),
    };
    let driving = async {
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let encoded = envelope.client_command(1)?;
        assert_eq!(
            encoded.command_type,
            wire::world_object::COMMAND_TYPE_USE_INTENT
        );
        let aim = wire::world_object::decode_use_intent_target(CAPS, encoded.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            aim.target,
            wire::world_object::UseTarget::ItemByDefinition(source)
        );
        assert_eq!(
            aim.use_with_position,
            Some(wire::actor_spell::SpellTargetPosition {
                x: TARGET.x,
                y: TARGET.y,
                floor: TARGET.floor,
            })
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                2,
                encoded.command_id,
                wire::CommandStatus::Accepted,
                refusal,
            )?,
        )
        .await?;
        Ok::<_, Error>(())
    };
    let ((), response) = tokio::try_join!(driving, async {
        Ok::<_, Error>(
            oteryn_client_runtime::world_interaction::send_framed_response(
                &mut session,
                &command,
                false,
            )
            .await?,
        )
    })?;
    let Response::Feedback(text) = response else {
        return Err("expected targeted rune refusal feedback".into());
    };
    assert_eq!(text, "Use with: illegal target or blocked line of sight");
    assert!(session.take_events().is_empty());
    assert_eq!(session.world_map_snapshot().as_ref(), Some(&base));

    let mut barrier_atlas = Vec::new();
    for (revision, payload, placed) in [(1, placement, true), (2, removal, false)] {
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                revision + 2,
                STATE_DOMAIN_WORLD_MAP_VIEW,
                revision,
                revision + 1,
                DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
                payload,
            )?,
        )
        .await?;
        let events = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                session.service_liveness(Duration::from_millis(1)).await?;
                let events = session.take_events();
                if !events.is_empty() {
                    return Ok::<_, Error>(events);
                }
            }
        })
        .await??;
        outbox.push(events);
        let Some(PlayEvent::Pushed(mut pushed)) = link.poll() else {
            return Err("live client dropped the recorded barrier update".into());
        };
        let items = map_stack(pushed.map.as_deref().ok_or("coalesced live map")?)?;
        assert_eq!(&items[..1], base_stack);
        assert_eq!(items.len(), if placed { 2 } else { 1 });
        if placed {
            assert_eq!(items[1].appearance_id, appearance);
            assert!(matches!(items[1].origin, MapOrigin::Handle(_)));
        }
        pushed.own_identity = Some(id(5));
        pushed.appearances = Some(vec![own_motion(origin, if placed { 0 } else { 500 })]);
        view.apply_pushed(&pushed)?;
        if placed {
            assert!(view.scene().sprites().len() > base_sprites);
            barrier_atlas = view.scene().atlas().rgba().to_vec();
        } else {
            assert_eq!(view.scene().sprites().len(), base_sprites);
        }
        let (step_link, mut step_commands, _outbox) = play_channel();
        let mut probe = view.clone();
        probe.arrow(StepDir::East);
        probe
            .tick(&step_link)
            .map_err(|error| format!("{error:?}"))?;
        step_commands.try_recv()?;
        assert_eq!(probe.camera_offset(Instant::now()).is_some(), !placed);
    }
    Ok(barrier_atlas)
}

// Domain-17 payloads recorded from the admitted C16a cast and expiry.
const SNAPSHOT: &[u8] = &[
    0x0a, 0x4e, 0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3,
    0xd4, 0x3a, 0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93,
    0x8d, 0xcf, 0x32, 0xbf, 0x12, 0x20, 0x9f, 0xe4, 0xe5, 0x04, 0x8e, 0x73, 0x95, 0xa5, 0x3b, 0xd2,
    0x1e, 0x23, 0x69, 0x8e, 0x62, 0x18, 0x57, 0xca, 0xbd, 0x1a, 0x4a, 0xbb, 0xf8, 0x34, 0x83, 0xb0,
    0xc4, 0x56, 0xff, 0x26, 0x38, 0x06, 0x22, 0x08, 0x08, 0xc8, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e,
    0x12, 0x17, 0x0a, 0x08, 0x08, 0xc8, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e, 0x12, 0x08, 0x08, 0x01,
    0x10, 0x01, 0x20, 0x00, 0x38, 0x64, 0x20, 0x96, 0x01, 0x12, 0x17, 0x0a, 0x08, 0x08, 0xca, 0x01,
    0x10, 0xc8, 0x01, 0x18, 0x0e, 0x12, 0x08, 0x08, 0x01, 0x10, 0x01, 0x20, 0x00, 0x38, 0x64, 0x20,
    0x96, 0x01,
];
const WALL_PLACEMENT: &[u8] = &[
    0x0a, 0x4e, 0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3,
    0xd4, 0x3a, 0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93,
    0x8d, 0xcf, 0x32, 0xbf, 0x12, 0x20, 0x9f, 0xe4, 0xe5, 0x04, 0x8e, 0x73, 0x95, 0xa5, 0x3b, 0xd2,
    0x1e, 0x23, 0x69, 0x8e, 0x62, 0x18, 0x57, 0xca, 0xbd, 0x1a, 0x4a, 0xbb, 0xf8, 0x34, 0x83, 0xb0,
    0xc4, 0x56, 0xff, 0x26, 0x38, 0x06, 0x22, 0x08, 0x08, 0xc8, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e,
    0x12, 0x23, 0x0a, 0x08, 0x08, 0xca, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e, 0x12, 0x08, 0x08, 0x01,
    0x10, 0x01, 0x20, 0x00, 0x38, 0x64, 0x12, 0x0a, 0x08, 0x88, 0x52, 0x10, 0x01, 0x28, 0x03, 0x38,
    0xd0, 0x10, 0x20, 0x96, 0x01,
];
const GROWTH_PLACEMENT: &[u8] = &[
    0x0a, 0x4e, 0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3,
    0xd4, 0x3a, 0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93,
    0x8d, 0xcf, 0x32, 0xbf, 0x12, 0x20, 0x9f, 0xe4, 0xe5, 0x04, 0x8e, 0x73, 0x95, 0xa5, 0x3b, 0xd2,
    0x1e, 0x23, 0x69, 0x8e, 0x62, 0x18, 0x57, 0xca, 0xbd, 0x1a, 0x4a, 0xbb, 0xf8, 0x34, 0x83, 0xb0,
    0xc4, 0x56, 0xff, 0x26, 0x38, 0x06, 0x22, 0x08, 0x08, 0xc8, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e,
    0x12, 0x23, 0x0a, 0x08, 0x08, 0xca, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e, 0x12, 0x08, 0x08, 0x01,
    0x10, 0x01, 0x20, 0x00, 0x38, 0x64, 0x12, 0x0a, 0x08, 0x9e, 0x52, 0x10, 0x01, 0x28, 0x03, 0x38,
    0xd2, 0x10, 0x20, 0x96, 0x01,
];
const REMOVAL: &[u8] = &[
    0x0a, 0x4e, 0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3,
    0xd4, 0x3a, 0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93,
    0x8d, 0xcf, 0x32, 0xbf, 0x12, 0x20, 0x9f, 0xe4, 0xe5, 0x04, 0x8e, 0x73, 0x95, 0xa5, 0x3b, 0xd2,
    0x1e, 0x23, 0x69, 0x8e, 0x62, 0x18, 0x57, 0xca, 0xbd, 0x1a, 0x4a, 0xbb, 0xf8, 0x34, 0x83, 0xb0,
    0xc4, 0x56, 0xff, 0x26, 0x38, 0x06, 0x22, 0x08, 0x08, 0xc8, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e,
    0x12, 0x17, 0x0a, 0x08, 0x08, 0xca, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e, 0x12, 0x08, 0x08, 0x01,
    0x10, 0x01, 0x20, 0x00, 0x38, 0x64, 0x20, 0x96, 0x01,
];

#[test]
fn replayed_wall_and_growth_render_above_ground_and_update_walk_prediction() -> Result<(), Error> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if std::env::var_os(oteryn_client::map::ASSET_DIR_ENV).as_deref() != Some(assets.as_os_str()) {
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "replayed_wall_and_growth_render_above_ground_and_update_walk_prediction",
                "--nocapture",
            ])
            .env(oteryn_client::map::ASSET_DIR_ENV, assets)
            .output()?;
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let mut atlas = Vec::new();
                    for (appearance, source, placement) in [
                        (2128, 3180_u32, WALL_PLACEMENT),
                        (2130, 3156_u32, GROWTH_PLACEMENT),
                    ] {
                        // TargetIllegal payload recorded through admitted USE in the C16a PostgreSQL case.
                        let refusal = [0x08, 0x12];
                        atlas.push(
                            tokio::time::timeout(
                                Duration::from_secs(20),
                                replay_variant(
                                    SNAPSHOT,
                                    placement,
                                    REMOVAL,
                                    &refusal,
                                    appearance,
                                    NonZeroU32::try_from(source)?,
                                ),
                            )
                            .await??,
                        );
                    }
                    assert_ne!(
                        atlas[0], atlas[1],
                        "Magic Wall and Wild Growth resolve distinct sprites"
                    );
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "client barrier replay thread panicked")?
}
