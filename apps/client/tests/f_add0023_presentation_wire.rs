use oteryn_client::play::{PlayView, play_channel, run_session};
use std::time::Duration;

// Frozen state-delta envelopes generated with protocol-oteryn's
// encode_presentation_batch and encode_state_delta. The combat batch contains
// red damage 7, green healing 1, off-floor orange damage 888 and sound 31+32.
// The private ambient frames switch to loop 25 and then stop it.
const COMBAT_FRAME: &[u8] = &[
    8, 9, 16, 1, 24, 2, 34, 174, 1, 8, 19, 16, 1, 24, 2, 32, 1, 42, 163, 1, 10, 44, 8, 1, 16, 1,
    50, 38, 8, 2, 18, 6, 8, 200, 1, 16, 144, 3, 26, 20, 10, 16, 1, 1, 1, 1, 1, 1, 112, 1, 128, 1,
    1, 1, 1, 1, 1, 1, 16, 1, 42, 4, 8, 7, 16, 1, 10, 44, 8, 1, 16, 2, 50, 38, 8, 4, 18, 6, 8, 200,
    1, 16, 144, 3, 26, 20, 10, 16, 1, 1, 1, 1, 1, 1, 112, 1, 128, 1, 1, 1, 1, 1, 1, 1, 16, 1, 42,
    4, 8, 1, 16, 2, 10, 47, 8, 1, 16, 3, 50, 41, 8, 3, 18, 8, 8, 200, 1, 16, 144, 3, 24, 6, 26, 20,
    10, 16, 1, 1, 1, 1, 1, 1, 112, 1, 128, 1, 1, 1, 1, 1, 1, 1, 16, 1, 42, 5, 8, 248, 6, 16, 4, 10,
    20, 8, 1, 16, 4, 58, 14, 10, 6, 8, 200, 1, 16, 144, 3, 16, 31, 24, 2, 32, 32,
];
const AMBIENT_CITY_FRAME: &[u8] = &[
    8, 9, 16, 1, 24, 3, 34, 18, 8, 101, 24, 1, 32, 1, 42, 10, 10, 8, 8, 1, 16, 1, 66, 2, 8, 25,
];
const AMBIENT_STOP_FRAME: &[u8] = &[
    8, 9, 16, 1, 24, 4, 34, 20, 8, 101, 16, 1, 24, 2, 32, 1, 42, 10, 10, 8, 8, 1, 16, 1, 66, 2, 8,
    0,
];

#[test]
fn production_presentation_frames_render_combat_glyphs_and_switch_ambient_audio()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    type Error = Box<dyn std::error::Error + Send + Sync>;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    use oteryn_session::test_support::wire;
                    use wire::world_spatial_entities::*;
                    const CAPS: &[u32] = &[6, 23, 288];
                    let id = |value: u8| {
                        let mut bytes = [value; 16];
                        bytes[6] = 0x70;
                        bytes[8] = 0x80;
                        bytes
                    };
                    let own = WorldSpatialEntity {
                        motion: None,
                        display_name: None,
                        kind: EntityKind::Player,
                        entity: EntityRef {
                            identity: id(1),
                            generation: 1,
                        },
                        position: wire::world_spatial::ActorPosition {
                            x: 100,
                            y: 200,
                            floor: 0,
                        },
                        detail: EntityDetail::Actor {
                            direction: wire::world_spatial::StepDirection::South,
                            appearance_ref: 0,
                            health_percent: 100,
                        },
                    };
                    let (client, mut server) = tokio::io::duplex(256 * 1024);
                    let (control, mut receiver) = tokio::sync::mpsc::channel(1);
                    let peer = tokio::spawn(async move {
                        let bootstrap = oteryn_session::read_frame(&mut server).await?;
                        assert_eq!(
                            wire::decode_wire_envelope(&bootstrap)?
                                .client_bootstrap()?
                                .supported_capabilities,
                            CAPS
                        );
                        oteryn_session::write_frame(
                            &mut server,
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
                        let entities = encode_world_spatial_entities_snapshot_with_fields(
                            &WorldSpatialEntitiesSnapshot {
                                content_generation: [7; 32],
                                actor_position: own.position,
                                own_identity: own.entity.identity,
                                entities: vec![own],
                            },
                            EntityFields::selected(CAPS),
                            &EntityLights::new(),
                        )
                        .map_err(|e| format!("{e:?}"))?;
                        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
                            .map_err(|e| format!("{e:?}"))?;
                        let presentation = wire::presentation::encode_presentation_snapshot();
                        let cooldowns = wire::presentation::encode_actor_cooldowns(
                            &wire::presentation::ActorCooldowns {
                                server_now_ms: 1,
                                rtt_ms: None,
                                entries: vec![],
                            },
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
                                    payload: &entities,
                                },
                                wire::DomainSnapshot {
                                    domain_id: 2,
                                    revision: 1,
                                    snapshot_type: 1,
                                    payload: &overlay,
                                },
                                wire::DomainSnapshot {
                                    domain_id: 19,
                                    revision: 1,
                                    snapshot_type: 1,
                                    payload: &presentation,
                                },
                                wire::DomainSnapshot {
                                    domain_id: 101,
                                    revision: 0,
                                    snapshot_type: 1,
                                    payload: &presentation,
                                },
                                wire::DomainSnapshot {
                                    domain_id: 20,
                                    revision: 1,
                                    snapshot_type: 1,
                                    payload: &cooldowns,
                                },
                            ],
                        )? {
                            oteryn_session::write_frame(&mut server, &frame).await?;
                        }
                        receiver.recv().await.ok_or("presentation control closed")?;
                        oteryn_session::write_frame(&mut server, COMBAT_FRAME).await?;
                        for frame in [AMBIENT_CITY_FRAME, AMBIENT_STOP_FRAME] {
                            oteryn_session::write_frame(&mut server, frame).await?;
                            receiver
                                .recv()
                                .await
                                .ok_or("ambient cue was not consumed")?;
                        }
                        Ok::<(), Error>(())
                    });
                    let session = oteryn_session::Session::admit(
                        client,
                        oteryn_session::Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: oteryn_session::CharacterId::decode(&id(5))?,
                            admission_material: b"presentation-fixture",
                            client_build_id: "presentation-wire",
                            supported_capabilities: CAPS,
                            deadline: Duration::from_secs(5),
                        },
                    )
                    .await?;
                    let mut view = PlayView::from_join(session.join_snapshot())?;
                    let baseline = glyph_pixels(&view);
                    let (link, commands, outbox) = play_channel();
                    let runner = tokio::spawn(run_session(session, commands, outbox));
                    control.send(()).await?;
                    let mut audio = Vec::new();
                    for cue_id in [25, 0] {
                        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                        loop {
                            view.tick(&link).map_err(|e| format!("{e:?}"))?;
                            audio.extend(
                                view.take_sound_cues()
                                    .into_iter()
                                    .map(|cue| (cue.id, cue.source, cue.ambient)),
                            );
                            if audio.iter().any(|cue| cue.0 == cue_id) {
                                break;
                            }
                            assert!(
                                tokio::time::Instant::now() < deadline,
                                "missing cue {cue_id}"
                            );
                            // The session publishes after its idle service window closes.
                            tokio::time::advance(Duration::from_millis(1)).await;
                        }
                        if cue_id == 25 {
                            // Built-in 3x5 glyphs use seven pixels for 7 and eight for 1.
                            let pixels = glyph_pixels(&view);
                            assert_eq!(
                                pixels[baseline.len()..],
                                [[255, 0, 0, 255]; 7]
                                    .into_iter()
                                    .chain([[102, 255, 102, 255]; 8])
                                    .collect::<Vec<_>>()
                            );
                            tokio::time::advance(Duration::from_secs(1)).await;
                            view.tick(&link).map_err(|e| format!("{e:?}"))?;
                            assert_eq!(
                                glyph_pixels(&view),
                                baseline,
                                "combat glyphs expire at 1 s"
                            );
                        }
                        control.send(()).await?;
                    }
                    use oteryn_session::PresentationSource::{Global, Others};
                    assert_eq!(
                        audio,
                        [
                            (31, Others, false),
                            (32, Others, false),
                            (25, Global, true),
                            (0, Global, true)
                        ]
                    );
                    drop(link);
                    tokio::time::timeout(Duration::from_secs(5), runner).await??;
                    peer.await??;
                    Ok::<(), Error>(())
                })
        })?
        .join()
        .map_err(|_| "presentation test thread panicked")?
}

fn glyph_pixels(view: &PlayView) -> Vec<[u8; 4]> {
    let scene = view.scene();
    let atlas = scene.atlas();
    scene
        .sprites()
        .instances()
        .iter()
        .filter(|quad| quad.size == [2.0, 2.0])
        .map(|quad| {
            let x = (quad.uv[0] * atlas.width() as f32) as usize;
            let y = (quad.uv[1] * atlas.height() as f32) as usize;
            let offset = (y * atlas.width() as usize + x) * 4;
            [
                atlas.rgba()[offset],
                atlas.rgba()[offset + 1],
                atlas.rgba()[offset + 2],
                atlas.rgba()[offset + 3],
            ]
        })
        .collect()
}
