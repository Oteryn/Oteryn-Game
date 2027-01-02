//! Replays admitted map packets and a targeted rune refusal through the live client.
use oteryn_client::combat_input::PlayCommand;
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEvent, PlayLink, PlayView, Pushed, play_channel, run_session};
use oteryn_client_runtime::world_interaction::{Action, Command, Response, Selection, Target};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, AppliedDelta, Session, SessionEvent, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use tokio::io::DuplexStream;
use tokio::sync::mpsc::error::TryRecvError;
use wire::world_map::{
    DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1, MapItem, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW,
    WorldMapViewSnapshot, decode_world_map_snapshot,
};
use wire::world_spatial::ActorPosition;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[
    4,
    6,
    11,
    wire::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    15,
    18,
    22,
    wire::appearance::CAPABILITY_APPEARANCE_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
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
    forecast: [u32; 8],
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
    let actor = own_actor(origin, forecast);
    let appearance_context = wire::appearance::Context {
        content_generation: content,
        cosmetics_digest: [0x35; 32],
    };
    let appearance = wire::appearance::Snapshot {
        catalogue: wire::appearance::Catalogue {
            context: appearance_context,
            root_revision: 1,
            selected: None,
            palette: vec![[0; 3]],
            outfits: vec![],
            mounts: vec![],
        },
        bindings: vec![wire::appearance::Binding {
            context: appearance_context,
            appearance_ref: 1,
            entity: actor.entity,
            root_revision: 1,
            condition_revision: 0,
            owner_time_us: 1,
            look: wire::appearance::Look::EmptyOutfit,
            selection_revision: None,
            forge_stacks: None,
        }],
        high_water: 1,
    }
    .encode()
    .map_err(|error| format!("{error:?}"))?;
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: content,
            actor_position: origin,
            own_identity: id(5),
            entities: vec![actor],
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
            wire::DomainSnapshot {
                domain_id: wire::appearance::STATE_DOMAIN_APPEARANCE,
                revision: 1,
                snapshot_type: wire::appearance::SNAPSHOT_TYPE_APPEARANCE,
                payload: &appearance,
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

fn own_actor(
    origin: ActorPosition,
    forecast: [u32; 8],
) -> wire::world_spatial_entities::WorldSpatialEntity {
    use wire::world_spatial_entities::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
    WorldSpatialEntity {
        motion: Some(wire::actor_motion::ActorMotion {
            prewalk_ms: forecast,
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
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

async fn apply_until(
    view: &mut PlayView,
    link: &PlayLink,
    delivered: impl Fn(&Pushed) -> bool,
) -> Result<Box<Pushed>, Error> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match link.poll() {
                Some(PlayEvent::Pushed(pushed)) => {
                    view.apply_pushed(&pushed)?;
                    if delivered(&pushed) {
                        return Ok(pushed);
                    }
                }
                Some(PlayEvent::Ended(class)) => {
                    return Err(format!("barrier replay ended: {class:?}").into());
                }
                _ => tokio::task::yield_now().await,
            }
        }
    })
    .await?
}

fn assert_east_prediction(view: &PlayView, phase: &str, predicts: bool) -> Result<(), Error> {
    let mut probe = view.clone();
    let (link, mut commands, _outbox) = play_channel();
    // Sample at zero glide age, even if the thread stalls during the input tick.
    let sample = Instant::now();
    probe.arrow(StepDir::East);
    probe.tick(&link).map_err(|error| format!("{error:?}"))?;
    let sent = commands.try_recv();
    if predicts {
        assert!(matches!(sent?, PlayCommand::RegisteredExchange { .. }));
    } else {
        // Without a forecast, a tile that nobody can walk on takes the key press.
        assert_eq!(sent.err(), Some(TryRecvError::Empty), "east step {phase}");
    }
    assert_eq!(
        probe.camera_offset(sample),
        predicts.then(|| [view.scene().view().tile_px() as f32, 0.0]),
        "east prewalk {phase}"
    );
    Ok(())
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
            baseline.header.content_generation,
            EAST_OPEN_FORECAST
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
    let (link, commands, outbox) = play_channel();
    let base = session.world_map_snapshot().ok_or("admitted map")?;
    let base_stack = map_stack(&base)?;
    assert_eq!(base_stack.len(), 1);
    outbox.push(vec![SessionEvent::WorldMapSnapshot(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: base.clone(),
    })]);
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

    let runner = tokio::spawn(run_session(session, commands, outbox));
    apply_until(&mut view, &link, |pushed| pushed.appearances.is_some()).await?;
    let base_sprites = view.scene().sprites().len();
    assert_east_prediction(&view, "before placement", true)?;

    use wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
    use wire::world_spatial_entities::{
        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, EntityFields, WorldSpatialEntitiesDelta,
        encode_world_spatial_entities_delta_with_fields,
    };
    let mut barrier_atlas = Vec::new();
    for (revision, phase, payload, forecast, placed) in [
        (1, "after placement", placement, EAST_BLOCKED_FORECAST, true),
        (2, "after removal", removal, EAST_OPEN_FORECAST, false),
    ] {
        let spatial = encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: baseline.header.content_generation,
                actor_position: origin,
                enter: vec![],
                update: vec![own_actor(origin, forecast)],
                leave: vec![],
            },
            EntityFields::selected(CAPS),
            &Default::default(),
        )
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                revision * 2 + 1,
                STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision,
                revision + 1,
                DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                &spatial,
            )?,
        )
        .await?;
        // The later map publication fences receipt of the forecast through Session
        // and the live runner, including when both deltas are coalesced.
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                revision * 2 + 2,
                STATE_DOMAIN_WORLD_MAP_VIEW,
                revision,
                revision + 1,
                DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
                payload,
            )?,
        )
        .await?;
        let pushed = apply_until(&mut view, &link, |pushed| pushed.map.is_some()).await?;
        let items = map_stack(pushed.map.as_deref().ok_or("coalesced live map")?)?;
        assert_eq!(&items[..1], base_stack);
        assert_eq!(items.len(), if placed { 2 } else { 1 });
        if placed {
            assert_eq!(items[1].appearance_id, appearance);
            assert!(matches!(items[1].origin, MapOrigin::Handle(_)));
        }
        assert_east_prediction(&view, phase, !placed)?;
        if placed {
            assert!(view.scene().sprites().len() > base_sprites);
            barrier_atlas = view.scene().atlas().rgba().to_vec();
        } else {
            assert_eq!(view.scene().sprites().len(), base_sprites);
        }
    }
    drop(link);
    tokio::time::timeout(Duration::from_secs(5), runner).await??;
    Ok(barrier_atlas)
}

// Actor motion is unselected in the bundle capture. Pair the captured map
// windows with negotiated actor-motion fixtures. Use the owner's observed
// clear-tile durations and script a blocked east forecast while the barrier is up.
const EAST_OPEN_FORECAST: [u32; 8] = [400, 400, 400, 400, 1200, 1200, 1200, 1200];
const EAST_BLOCKED_FORECAST: [u32; 8] = [400, 0, 400, 400, 1200, 1200, 1200, 1200];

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
fn replayed_wall_and_growth_render_and_gate_east_prewalk() -> Result<(), Error> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if std::env::var_os(oteryn_client::map::ASSET_DIR_ENV).as_deref() != Some(assets.as_os_str()) {
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "replayed_wall_and_growth_render_and_gate_east_prewalk",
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
