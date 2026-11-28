use super::*;
use oteryn_session::ServerMessage;

#[test]
fn gap_0575_server_message_categories() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::bevy_shell::owner::ActivePlay;
    use crate::play::play_channel;
    use oteryn_protocol_oteryn::zones_nologout::{
        CAPABILITY_SERVER_MESSAGE_CATEGORY_V1, CAPABILITY_ZONES_NOLOGOUT_V1,
        SERVER_MESSAGES_EMPTY_SNAPSHOT, STATE_DOMAIN_SERVER_MESSAGES, ServerMessageCategory,
        ServerNotification, encode_server_notification,
    };
    use oteryn_session::test_support::wire;
    use oteryn_session::{
        Admission, CLIENT_SUPPORTED_CAPABILITIES, Session, read_frame, write_frame,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let deadline = Duration::from_secs(3);
            let warning = "Server is saving the game in 1 minute(s). Please logout.";
            let event = "The raid has arrived.";
            let team = "There is a new request to join your team.";
            let broadcast = "The world is restarting.";
            let events = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (client, mut peer) = tokio::io::duplex(16 * 1024);
                    let selected = [
                        CAPABILITY_ZONES_NOLOGOUT_V1,
                        CAPABILITY_SERVER_MESSAGE_CATEGORY_V1,
                    ];
                    let mut id = [1; 16];
                    id[6] = 0x70;
                    id[8] = 0x80;
                    let server = async {
                        let bootstrap = read_frame(&mut peer).await?;
                        let envelope = wire::decode_wire_envelope(&bootstrap)?;
                        let bootstrap = envelope.client_bootstrap()?;
                        assert!(
                            selected
                                .iter()
                                .all(|id| bootstrap.supported_capabilities.contains(id))
                        );
                        write_frame(
                            &mut peer,
                            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                                game_session_id: wire::GameSessionId::decode(&id)?,
                                world_id: wire::WorldId::decode(&id)?,
                                channel_id: wire::ChannelId::decode(&id)?,
                                connection_generation: 1,
                                current_server_sequence: 0,
                                next_command_id: 1,
                                schema_revision: 1,
                                selected_capabilities: &selected,
                            })?,
                        )
                        .await?;
                        let spatial = wire::world_spatial::encode_world_spatial(
                            &wire::world_spatial::WorldSpatialObservation {
                                content_generation: [1; 32],
                                actor_position: wire::world_spatial::ActorPosition {
                                    x: 100,
                                    y: 100,
                                    floor: 7,
                                },
                            },
                        );
                        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
                            .map_err(|error| format!("{error:?}"))?;
                        let domains = [
                            wire::DomainSnapshot {
                                domain_id: 1,
                                revision: 1,
                                snapshot_type: 1,
                                payload: &spatial,
                            },
                            wire::DomainSnapshot {
                                domain_id: 2,
                                revision: 1,
                                snapshot_type: 1,
                                payload: &overlay,
                            },
                            wire::DomainSnapshot {
                                domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                                revision: 1,
                                snapshot_type: 1,
                                payload: SERVER_MESSAGES_EMPTY_SNAPSHOT,
                            },
                        ];
                        for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
                            write_frame(&mut peer, &frame).await?;
                        }
                        for (revision, message, category) in [
                            (
                                1,
                                ServerMessage::Warning(warning.into()),
                                ServerMessageCategory::System,
                            ),
                            (
                                2,
                                ServerMessage::Advance(event.into()),
                                ServerMessageCategory::Raid,
                            ),
                            (
                                3,
                                ServerMessage::StatusText(team.into()),
                                ServerMessageCategory::TeamFinder,
                            ),
                            // The category controls placement even with a status-text body.
                            (
                                4,
                                ServerMessage::StatusText(broadcast.into()),
                                ServerMessageCategory::Global,
                            ),
                        ] {
                            let payload = encode_server_notification(&ServerNotification {
                                message,
                                category,
                            })
                            .map_err(|error| format!("{error:?}"))?;
                            write_frame(
                                &mut peer,
                                &wire::encode_state_delta(
                                    1,
                                    revision,
                                    STATE_DOMAIN_SERVER_MESSAGES,
                                    revision,
                                    revision + 1,
                                    1,
                                    &payload,
                                )?,
                            )
                            .await?;
                        }
                        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                    };
                    let (mut session, ()) = tokio::try_join!(
                        async {
                            Ok(Session::admit(
                                client,
                                Admission {
                                    appearance_items: None,
                                    schema_revision: 1,
                                    character_id: wire::CharacterId::decode(&id)?,
                                    admission_material: b"grant",
                                    client_build_id: "gap-0575-test",
                                    supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                                    deadline,
                                },
                            )
                            .await?)
                        },
                        server,
                    )?;
                    let events = session.wait_for_events(deadline).await?;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(events)
                })?;

            let mut host = HostOwner::new(None).map_err(|error| error.to_string())?;
            let (link, _, outbox) = play_channel();
            let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
            view.use_shared_frontend();
            outbox.push(events);
            view.tick(&link).map_err(|_| "play tick")?;
            assert_eq!(
                view.server_messages()
                    .map(|delta| (delta.new_revision, delta.value.category))
                    .collect::<Vec<_>>(),
                [
                    (2, ServerMessageCategory::System),
                    (3, ServerMessageCategory::Raid),
                    (4, ServerMessageCategory::TeamFinder),
                    (5, ServerMessageCategory::Global),
                ]
            );
            host.play = Some(ActivePlay { view, link });
            let mut app = App::new();
            app.insert_non_send(host)
                .init_resource::<Time<Real>>()
                .init_resource::<ScreenMessages>()
                .add_systems(Update, project);
            let labels = [
                (Area::Center, broadcast, [245, 94, 94]),
                (Area::Top, event, [255; 3]),
                (Area::Bottom, team, [255; 3]),
            ]
            .map(|(area, text, color)| {
                let entity = app
                    .world_mut()
                    .spawn((ScreenArea(area), Text::default(), TextColor::default()))
                    .id();
                (entity, text, color)
            });
            app.update();
            for (entity, text, [r, g, b]) in labels {
                assert_eq!(
                    app.world().get::<Text>(entity).ok_or("screen label")?.0,
                    text
                );
                assert_eq!(
                    app.world()
                        .get::<TextColor>(entity)
                        .ok_or("screen color")?
                        .0,
                    Color::srgb_u8(r, g, b)
                );
            }
            use oteryn_input_actions::{
                ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
            };
            let host = app.world().non_send::<HostOwner>();
            assert!(
                host.play.as_ref().ok_or("play")?.view.notification_input(&[
                    NormalizedInputEvent::Key {
                        code: KeyCode::new(69)?,
                        state: ButtonState::Pressed,
                        modifiers: Modifiers::one(Modifier::Control)
                            .with(Modifier::Alt)
                            .with(Modifier::Shift),
                        repeat: false,
                    }
                ])
            );
            app.update();
            for (entity, _, _) in labels {
                assert!(
                    app.world()
                        .get::<Text>(entity)
                        .ok_or("screen label")?
                        .0
                        .is_empty()
                );
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "gap 0575 test thread failed")?
}
