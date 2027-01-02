use crate::play::{PlayView, Pushed};
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire;
use oteryn_session::world_clock::WorldClock;
use oteryn_session::{ActorPosition, AppliedDelta, Session, SessionEvent};
use std::time::Duration;
#[test]
fn clxa_character_light_reaches_native_scene_and_expires_on_update()
-> Result<(), oteryn_renderer::BatchError> {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance,
    };
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let entry = VisibleAppearance {
        forge_stacks: None,
        entity: oteryn_session::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position: ActorPosition {
                x: 0,
                y: 0,
                floor: 7,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        },
        look: None,
        light: Some((8, 215)),
    };
    let clock = WorldClock {
        tibian_minute: 0,
        light_level: 0,
        light_color: 215,
    };
    view.apply_pushed(&Pushed {
        world_clock: Some(clock),
        appearances: Some(vec![entry.clone()]),
        ..Default::default()
    })?;
    assert_eq!(view.scene().sprites().lighting.sources.len(), 1);
    let source = view.scene().sprites().lighting.sources[0];
    assert_eq!(
        view.scene().sprites().lighting.sample(source.position),
        [1.0; 3]
    );
    assert_eq!(
        view.scene()
            .sprites()
            .lighting
            .sample([source.position[0] + source.radius, source.position[1]]),
        [0.0; 3]
    );
    view.apply_pushed(&Pushed::default())?;
    assert_eq!(view.scene().sprites().lighting.sources.len(), 1);
    let other_floor = VisibleAppearance {
        entity: oteryn_session::WorldSpatialEntity {
            position: ActorPosition {
                floor: 6,
                ..entry.entity.position
            },
            ..entry.entity
        },
        ..entry.clone()
    };
    view.apply_pushed(&Pushed {
        appearances: Some(vec![other_floor]),
        ..Default::default()
    })?;
    assert!(view.scene().sprites().lighting.sources.is_empty());
    view.apply_pushed(&Pushed {
        appearances: Some(vec![VisibleAppearance {
            forge_stacks: None,
            light: None,
            ..entry
        }]),
        ..Default::default()
    })?;
    assert!(view.scene().sprites().lighting.sources.is_empty());
    Ok(())
}
#[test]
fn show_lights_removes_point_lights_and_restores_the_current_ones() -> TestResult<()> {
    use oteryn_session::{
        EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance, WorldSpatialEntity,
    };
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let lit = |light| VisibleAppearance {
        entity: WorldSpatialEntity {
            entity: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            kind: EntityKind::Player,
            position: ActorPosition {
                x: 1,
                y: 0,
                floor: 7,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
            motion: None,
            display_name: None,
        },
        look: None,
        light: Some(light),
        forge_stacks: None,
    };
    view.apply_pushed(&Pushed {
        world_clock: Some(WorldClock {
            tibian_minute: 0,
            light_level: 0,
            light_color: 215,
        }),
        appearances: Some(vec![lit((8, 215))]),
        ..Default::default()
    })?;
    let lights = |view: &PlayView| {
        let lighting = &view.scene().sprites().lighting;
        (
            lighting.ambient,
            lighting
                .sources
                .iter()
                .map(|s| (s.radius, s.color))
                .collect::<Vec<_>>(),
        )
    };
    let source = |view: &PlayView, level: f32, color| {
        (
            level * view.scene().view().tile_px() as f32,
            oteryn_renderer::lighting::light_color(color),
        )
    };
    assert_eq!(lights(&view), ([0; 3], vec![source(&view, 8., 215)]));

    let mut preferences = view.preferences().clone();
    preferences.show_lights = false;
    view.set_preferences(preferences.clone())?;
    assert_eq!(lights(&view), ([255; 3], Vec::new()));
    // The light changes while lights are hidden.
    view.apply_pushed(&Pushed {
        appearances: Some(vec![lit((5, 180))]),
        ..Default::default()
    })?;
    assert_eq!(lights(&view), ([255; 3], Vec::new()));

    preferences.show_lights = true;
    view.set_preferences(preferences)?;
    assert_eq!(lights(&view), ([0; 3], vec![source(&view, 5., 180)]));
    Ok(())
}
#[test]
fn clock_and_light_survive_scene_rebuilds() -> Result<(), oteryn_renderer::BatchError> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let original = view.scene().atlas().rgba().to_vec();
    view.apply_pushed(&Pushed {
        world_clock: Some(WorldClock {
            tibian_minute: 1439,
            light_level: 128,
            light_color: 180,
        }),
        ..Pushed::default()
    })?;
    assert_eq!(view.world_clock_text().as_deref(), Some("23:59"));
    assert_eq!(view.scene().atlas().rgba(), original);
    let lit = view.scene().sprites().lighting.clone();
    assert_eq!(lit.ambient, [128, 0, 0]);
    view.apply_pushed(&Pushed::default())?;
    assert_eq!(view.scene().sprites().lighting, lit);
    Ok(())
}

#[test]
fn outdoor_ambient_tracks_clock_without_sky_tint() -> TestResult<()> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    assert!(!view.scene().has_roof());
    let mut preferences = view.preferences().clone();
    preferences.ambient_brightness = 0;
    preferences.graphics.ambient = 0;
    view.set_preferences(preferences.clone())?;
    for level in [0, 250, 128, 40] {
        view.apply_pushed(&Pushed {
            world_clock: Some(WorldClock {
                tibian_minute: 0,
                light_level: level,
                light_color: 215,
            }),
            ..Pushed::default()
        })?;
        assert_eq!(view.scene().sprites().lighting.ambient, [level; 3]);
    }
    preferences.ambient_brightness = 40;
    view.set_preferences(preferences)?;
    assert_eq!(view.scene().sprites().lighting.ambient, [102; 3]);
    Ok(())
}

#[test]
fn ambient_preference_changes_confirmed_clock_lighting() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    view.apply_pushed(&Pushed {
        world_clock: Some(WorldClock {
            tibian_minute: 0,
            light_level: 0,
            light_color: 215,
        }),
        ..Pushed::default()
    })?;
    assert_eq!(view.scene().sprites().lighting.ambient, [0; 3]);
    let mut preferences = view.preferences().clone();
    preferences.ambient_brightness = 40;
    view.set_preferences(preferences.clone())?;
    assert_eq!(view.scene().sprites().lighting.ambient, [102; 3]);
    view.apply_pushed(&Pushed::default())?;
    assert_eq!(view.scene().sprites().lighting.ambient, [102; 3]);
    preferences.ambient_brightness = 101;
    assert!(view.set_preferences(preferences).is_err());
    Ok(())
}

#[test]
fn local_player_gets_minimum_light_without_reported_personal_light()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance,
        WorldSpatialEntity,
    };
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    view.scene.set_own_identity([1; 16]);
    let own = VisibleAppearance {
        entity: WorldSpatialEntity {
            motion: None,
            entity: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position: ActorPosition {
                x: 0,
                y: 0,
                floor: 7,
            },
            kind: EntityKind::Player,
            display_name: None,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        },
        light: None,
        look: None,
        forge_stacks: None,
    };
    for (reported, radius, color) in [
        (None, 2.0, 215),
        (Some((0, 0)), 2.0, 215),
        (Some((1, 0)), 1.0, 215),
        (Some((8, 180)), 8.0, 180),
    ] {
        view.appearances = vec![VisibleAppearance {
            light: reported,
            ..own.clone()
        }];
        view.world_clock = Some(WorldClock {
            tibian_minute: 0,
            light_level: 0,
            light_color: 215,
        });
        view.light_scene()?;
        let sources = &view.scene().sprites().lighting.sources;
        assert_eq!(sources.len(), 1);
        assert_eq!(
            sources[0].radius,
            radius * view.scene().view().tile_px() as f32
        );
        assert_eq!(
            sources[0].color,
            oteryn_renderer::lighting::light_color(color)
        );
        if reported.is_none() {
            assert_eq!(
                view.scene().sprites().lighting.sample(sources[0].position),
                [0.4; 3]
            );
        }
    }
    Ok(())
}

#[test]
fn global_underground_floor_gets_minimum_personal_light_in_daylight()
-> Result<(), oteryn_renderer::BatchError> {
    use oteryn_session::{
        EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance, WorldSpatialEntity,
    };

    let floor = oteryn_session::world_map::SURFACE_FLOOR + 1;
    let mut view = PlayView::new(TileCoord::new(0, 0), floor, &[])?;
    let identity = [1; 16];
    view.apply_pushed(&Pushed {
        own_identity: Some(identity),
        world_clock: Some(WorldClock {
            tibian_minute: 720,
            light_level: 200,
            light_color: 215,
        }),
        appearances: Some(vec![VisibleAppearance {
            entity: WorldSpatialEntity {
                entity: EntityRef {
                    identity,
                    generation: 1,
                },
                kind: EntityKind::Player,
                position: ActorPosition { x: 0, y: 0, floor },
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            },
            light: None,
            look: None,
            forge_stacks: None,
        }]),
        ..Pushed::default()
    })?;
    let lights = &view.scene().sprites().lighting.sources;
    assert_eq!(lights.len(), 1);
    assert_eq!(lights[0].radius, 2.0 * view.scene().view().tile_px() as f32);
    Ok(())
}

#[test]
fn visible_upper_floor_actor_light_uses_projected_tile() -> Result<(), oteryn_renderer::BatchError>
{
    use oteryn_session::{
        EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance, WorldSpatialEntity,
    };

    let floor = oteryn_session::world_map::SURFACE_FLOOR;
    let SessionEvent::WorldMapSnapshot(delta) = signed_map_event(floor) else {
        return Err(oteryn_renderer::BatchError::InvalidView);
    };
    let mut map = delta.value;
    let at = map.header.origin;
    let upper = ActorPosition {
        x: at.x + 1,
        y: at.y + 1,
        floor: floor - 1,
    };
    let mut upper_tile = map.tiles[0].clone();
    upper_tile.position = upper;
    map.tiles.push(upper_tile);
    map.header.first_visible_floor = upper.floor;
    let mut view = PlayView::new(TileCoord::new(at.x, at.y), floor, &[])?;
    view.apply_pushed(&Pushed {
        map: Some(Box::new(map.clone())),
        appearances: Some(vec![VisibleAppearance {
            entity: WorldSpatialEntity {
                entity: EntityRef {
                    identity: [2; 16],
                    generation: 1,
                },
                kind: EntityKind::Player,
                position: upper,
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            },
            light: Some((8, 215)),
            look: None,
            forge_stacks: None,
        }]),
        ..Pushed::default()
    })?;

    let scene = view.scene();
    let [x, y] = scene.view().tile_to_screen(TileCoord::new(at.x, at.y));
    let half_tile = scene.view().tile_px() as f32 / 2.0;
    let lights = &scene.sprites().lighting.sources;
    assert_eq!(lights.len(), 1);
    assert_eq!(lights[0].position, [x + half_tile, y + half_tile]);

    map.header.first_visible_floor = floor;
    view.apply_pushed(&Pushed {
        map: Some(Box::new(map)),
        ..Pushed::default()
    })?;
    assert!(view.scene().sprites().lighting.sources.is_empty());
    Ok(())
}

#[test]
fn a_replaced_snapshot_brings_its_clock_and_weather() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{GatedSnapshot, world_clock, world_weather};
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let (link, _commands, outbox) = crate::play::play_channel();
    let rain = world_weather::WorldWeather::Active {
        binding_token: [1; 32],
        absolute_slot: 0,
        kind: 3,
        intensity: 3,
    };
    let clock = WorldClock {
        tibian_minute: 720,
        light_level: 255,
        light_color: 215,
    };
    let clock = world_clock::encode_world_clock(clock).map_err(|error| format!("{error:?}"))?;
    let rain = world_weather::encode_world_weather(rain).map_err(|error| format!("{error:?}"))?;
    let replaced = [(18, clock), (22, rain)].map(|(domain_id, payload)| {
        SessionEvent::GatedSnapshotReplaced(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: GatedSnapshot {
                domain_id,
                snapshot_type: 1,
                revision: 1,
                payload,
            },
        })
    });
    outbox.push(replaced.into());
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert_eq!(view.world_clock_text().as_deref(), Some("12:00"));
    assert!(matches!(
        view.world_weather,
        Some(world_weather::WorldWeather::Active { kind: 3, .. })
    ));
    Ok(())
}

#[test]
fn roofless_underground_tile_at_native_floor_minus_8_uses_indoor_ambient() -> TestResult<()> {
    use wire::world_clock::{
        CAPABILITY_WORLD_LIGHT_V1, STATE_DOMAIN_WORLD_CLOCK, encode_world_clock,
    };

    with_projection_runtime(async {
        let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
        let mut preferences = view.preferences().clone();
        preferences.graphics.ambient = 40;
        preferences.graphics.indoor = 50;
        view.set_preferences(preferences)?;

        let (link, _commands, outbox) = crate::play::play_channel();
        outbox.push(vec![signed_map_event(-8)]);
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert_eq!(view.floor(), -8);
        assert!(!view.scene().has_roof());

        let clock = WorldClock {
            tibian_minute: 720,
            light_level: 200,
            light_color: 215,
        };
        let encode = |clock| encode_world_clock(clock).map_err(|error| format!("{error:?}"));
        outbox.push(
            session_delta(
                CAPABILITY_WORLD_LIGHT_V1,
                STATE_DOMAIN_WORLD_CLOCK,
                &encode(WorldClock::default())?,
                &encode(clock)?,
            )
            .await?,
        );
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert_eq!(view.world_clock_text().as_deref(), Some("12:00"));
        assert_eq!(view.scene().sprites().lighting.ambient, [51; 3]);
        Ok(())
    })
}

pub(super) type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) fn with_projection_runtime(
    test: impl std::future::Future<Output = TestResult<()>> + Send + 'static,
) -> TestResult<()> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(test).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "native projection test thread failed")?
        .map_err(Into::into)
}

pub(super) fn signed_map_event(floor: i16) -> SessionEvent {
    use oteryn_session::world_map::{
        MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot,
    };

    let position = ActorPosition {
        x: 100,
        y: 200,
        floor,
    };
    // Domain 17's codec currently accepts 0..=15. Supply the signed window at
    // the native projection boundary and exercise the negotiated codec for the visual delta.
    SessionEvent::WorldMapSnapshot(AppliedDelta {
        server_sequence: 0,
        base_revision: 0,
        new_revision: 1,
        value: WorldMapViewSnapshot {
            header: MapViewHeader {
                origin: position,
                first_visible_floor: floor,
                content_generation: [1; 32],
                bundle_digest: [2; 32],
                reset_epoch: 1,
            },
            tiles: vec![MapTile {
                position,
                items: vec![MapItem {
                    definition: MapDefinition::Item(std::num::NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::DisplayOnly,
                    appearance_id: 0,
                }],
                more: false,
                ground_speed: 0,
            }],
        },
    })
}

pub(super) async fn session_delta(
    capability: u32,
    domain: u32,
    snapshot: &[u8],
    delta: &[u8],
) -> TestResult<Vec<SessionEvent>> {
    use wire::world_spatial_entities::{
        EntityDetail, EntityFields, EntityKind, EntityLights, EntityRef,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_fields,
    };

    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let caps = [6, capability];
    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: id,
            entities: vec![WorldSpatialEntity {
                entity: EntityRef {
                    identity: id,
                    generation: 1,
                },
                kind: EntityKind::Player,
                position,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            }],
        },
        EntityFields::selected(&caps),
        &EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let objects = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let deadline = Duration::from_secs(2);
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    oteryn_session::write_frame(
        &mut peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id)?,
            world_id: wire::WorldId::decode(&id)?,
            channel_id: wire::ChannelId::decode(&id)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &caps,
        })?,
    )
    .await?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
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
                payload: &objects,
            },
            wire::DomainSnapshot {
                domain_id: domain,
                revision: 1,
                snapshot_type: 1,
                payload: snapshot,
            },
        ],
    )? {
        oteryn_session::write_frame(&mut peer, &frame).await?;
    }
    let mut session = Session::admit(
        client,
        oteryn_session::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id)?,
            admission_material: b"projection-test",
            client_build_id: "oteryn-client/test",
            supported_capabilities: &caps,
            deadline,
        },
    )
    .await?;
    let frame = wire::encode_state_delta(1, 1, domain, 1, 2, 1, delta)?;
    oteryn_session::write_frame(&mut peer, &frame).await?;
    Ok(session.wait_for_events(deadline).await?)
}
