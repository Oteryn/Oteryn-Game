use oteryn_client::play::{PlayLink, PlayView, Pushed, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, Admission, Session, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
const DEADLINE: Duration = Duration::from_secs(3);
const ID: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1];
const POSITION: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};

// Frozen domain 22 payloads from the r1 design across the period boundary:
// Thais rain (slot 11, intensity 2), Ankrahmun heat haze (slot 12, intensity 3),
// then a missing observation. Envelopes below supply transport-local cursors.
const RAIN: &[u8] = &[
    8, 2, 18, 32, 149, 178, 246, 254, 23, 247, 210, 152, 218, 181, 254, 71, 50, 174, 54, 242, 39,
    114, 126, 247, 152, 46, 141, 64, 124, 180, 227, 77, 50, 74, 101, 168, 24, 11, 32, 3, 40, 2,
];
const HEAT_HAZE: &[u8] = &[
    8, 2, 18, 32, 149, 178, 246, 254, 23, 247, 210, 152, 218, 181, 254, 71, 50, 174, 54, 242, 39,
    114, 126, 247, 152, 46, 141, 64, 124, 180, 227, 77, 50, 74, 101, 168, 24, 12, 32, 8, 40, 3,
];
const UNAVAILABLE: &[u8] = &[8, 1];

async fn admit(peer: &mut DuplexStream, client: DuplexStream) -> TestResult<Session<DuplexStream>> {
    use wire::world_spatial_entities::{
        EntityDetail, EntityFields, EntityKind, EntityLights, EntityRef,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_fields,
    };
    let caps = [6, 26];
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: POSITION,
            own_identity: ID,
            entities: vec![WorldSpatialEntity {
                entity: EntityRef {
                    identity: ID,
                    generation: 1,
                },
                kind: EntityKind::Player,
                position: POSITION,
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
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&ID)?,
            world_id: wire::WorldId::decode(&ID)?,
            channel_id: wire::ChannelId::decode(&ID)?,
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
                domain_id: 22,
                revision: 1,
                snapshot_type: 1,
                payload: RAIN,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&ID)?,
            admission_material: b"regional-weather-recording",
            client_build_id: "weather-replay-test",
            supported_capabilities: &caps,
            deadline: DEADLINE,
        },
    )
    .await?)
}

async fn present_weather(
    view: &mut PlayView,
    link: &PlayLink,
    expected: wire::world_weather::WorldWeather,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(event) = link.poll() {
                match event {
                    oteryn_client::play::PlayEvent::Pushed(pushed) => {
                        view.apply_pushed(&pushed)?;
                        if let Some(weather) = pushed.world_weather {
                            assert_eq!(weather, expected);
                            return Ok(());
                        }
                    }
                    oteryn_client::play::PlayEvent::Ended(class) => {
                        return Err(
                            format!("session ended before weather publication: {class:?}").into(),
                        );
                    }
                    _ => {}
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

fn expected_tint(
    source: &oteryn_renderer::AtlasImage,
    color: [u8; 3],
    weight: i32,
) -> TestResult<oteryn_renderer::AtlasImage> {
    let mut rgba = source.rgba().to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        for (sample, target) in pixel.iter_mut().zip(color) {
            let original = i32::from(*sample);
            *sample =
                u8::try_from(original + ((i32::from(target) - original) * weight).div_euclid(255))?;
        }
    }
    Ok(oteryn_renderer::AtlasImage::new(
        source.cell_px(),
        source.width() / source.cell_px(),
        source.height() / source.cell_px(),
        rgba,
    )?)
}

#[test]
fn recorded_weather_snapshot_and_replacements_update_the_overlay() -> TestResult {
    use wire::world_weather::WorldWeather;
    // Tibia's Mini World Changes are local events rather than a reference for the
    // shipped regional scheduling or underground visibility rule:
    // https://tibia.fandom.com/wiki/Mini_World_Changes
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let runtime = oteryn_client_runtime::ClientRuntime::new()?;
                runtime.block_on(async {
                    let (client, mut peer) = tokio::io::duplex(64 * 1024);
                    let session = admit(&mut peer, client).await?;
                    let (link, commands, outbox) = play_channel();
                    let session = tokio::spawn(run_session(session, commands, outbox));
                    let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
                    let neutral = view.scene().atlas().clone();
                    let binding_token = RAIN[4..36].try_into()?;
                    present_weather(
                        &mut view,
                        &link,
                        WorldWeather::Active {
                            binding_token,
                            absolute_slot: 11,
                            kind: 3,
                            intensity: 2,
                        },
                    )
                    .await?;
                    let rain = expected_tint(&neutral, [65, 105, 155], 48)?;
                    assert_eq!(view.scene().atlas(), &rain);
                    view.apply_pushed(&Pushed {
                        own: Some(ActorPosition {
                            floor: 8,
                            ..POSITION
                        }),
                        ..Pushed::default()
                    })?;
                    assert_eq!(view.scene().atlas(), &neutral);
                    view.apply_pushed(&Pushed {
                        own: Some(POSITION),
                        ..Pushed::default()
                    })?;
                    assert_eq!(view.scene().atlas(), &rain);
                    write_frame(
                        &mut peer,
                        &wire::encode_state_delta(1, 1, 22, 1, 2, 1, HEAT_HAZE)?,
                    )
                    .await?;
                    present_weather(
                        &mut view,
                        &link,
                        WorldWeather::Active {
                            binding_token,
                            absolute_slot: 12,
                            kind: 8,
                            intensity: 3,
                        },
                    )
                    .await?;
                    assert_eq!(
                        view.scene().atlas(),
                        &expected_tint(&neutral, [235, 175, 100], 72)?,
                    );
                    write_frame(
                        &mut peer,
                        &wire::encode_state_delta(1, 2, 22, 2, 3, 1, UNAVAILABLE)?,
                    )
                    .await?;
                    present_weather(&mut view, &link, WorldWeather::Unavailable).await?;
                    assert_eq!(view.scene().atlas(), &neutral);
                    drop(link);
                    tokio::time::timeout(DEADLINE, session).await??;
                    Ok::<(), Box<dyn std::error::Error>>(())
                })??;
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "weather replay thread panicked")??;
    Ok(())
}
