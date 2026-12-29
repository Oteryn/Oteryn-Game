use super::*;
use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

const DEADLINE: Duration = Duration::from_secs(3);
const TRADE: u32 = player_trade::STATE_DOMAIN_PLAYER_TRADE;
const ARTWORK: u32 = player_trade::CAPABILITY_PLAYER_TRADE_ARTWORK_V1;

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn serve_join(peer: &mut DuplexStream, caps: &[u32], payload: &[u8]) -> TestResult {
    use wire::world_spatial_entities as spatial;
    let _ = read_frame(peer).await?;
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
            selected_capabilities: caps,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let own = [5; 16];
    let entities = spatial::encode_world_spatial_entities_snapshot_with_item_handles(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: own,
            entities: vec![spatial::WorldSpatialEntity {
                entity: EntityRef {
                    identity: own,
                    generation: 1,
                },
                position,
                kind: spatial::EntityKind::Player,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                display_name: None,
                motion: None,
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            payload: &entities,
        },
        wire::DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
        wire::DomainSnapshot {
            domain_id: TRADE,
            revision: 1,
            snapshot_type: 1,
            payload,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn install_artwork_renderer(app: &mut App) -> TestResult {
    use super::super::super::{projection, viewport::WorldViewport};
    use crate::bevy_shell::scene;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("missing play")?
        .view
        .prime_icon_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    app.init_resource::<scene::SceneCache>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .init_resource::<WorldViewport>()
        .add_systems(
            Update,
            (
                projection::prepare_item_appearances,
                scene::project,
                projection::item_appearances,
            )
                .chain()
                .after(project),
        );
    app.world_mut()
        .spawn((Window::default(), bevy::window::PrimaryWindow));
    Ok(())
}

fn rendered_row(app: &mut App, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    let atlas = app
        .world()
        .resource::<crate::bevy_shell::scene::SceneCache>()
        .atlas_image()
        .ok_or("missing scene atlas")?
        .clone();
    app.world_mut()
        .query::<(&ImageNode, &ChildOf, &Name)>()
        .iter(app.world())
        .filter(|(image, _, name)| {
            image.image == atlas
                && image.color == Color::WHITE
                && image.rect.is_some()
                && name.as_str() == "Item appearance 3031"
        })
        .map(|(_, parent, _)| parent.parent())
        .find(|&entity| {
            app.world()
                .get::<Action>(entity)
                .is_some_and(|action| action.kind == kind)
        })
        .ok_or_else(|| "missing artwork on the trade action row".into())
}

fn assert_projection(app: &App, expected: &player_trade::State) {
    assert_eq!(
        app.world()
            .resource::<State>()
            .snapshot
            .as_ref()
            .and_then(|panel| panel.state.as_ref()),
        Some(expected)
    );
}

fn encode_artwork(state: &player_trade::State) -> Result<Vec<u8>, String> {
    player_trade::encode_state_negotiated(state, true, true).map_err(|error| format!("{error:?}"))
}

async fn exercise_trade_artwork() -> TestResult {
    let caps = &[4, 6, 60, 501, ARTWORK];
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let mut initial = panel().state.ok_or("missing trade fixture")?;
    let gold = std::num::NonZeroU16::new(3031);
    initial
        .own
        .as_mut()
        .ok_or("missing own offer")?
        .appearance_id = gold;
    let counter = initial.counter.as_mut().ok_or("missing counter offer")?;
    counter.appearance_id = gold;
    let mut counter = *counter;
    let payload = encode_artwork(&initial)?;
    let (joined, served) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"trade-artwork",
                client_build_id: "trade-artwork-test",
                supported_capabilities: caps,
                deadline: DEADLINE,
            }
        ),
        serve_join(&mut peer, caps, &payload),
    );
    served?;
    let mut session = joined?;
    assert!(oteryn_session::CLIENT_SUPPORTED_CAPABILITIES.contains(&ARTWORK));

    let (mut app, mut commands, outbox) = app()?;
    install_artwork_renderer(&mut app)?;
    outbox.bevy_trade_initialize(session.player_trade_state());
    app.update();
    assert_projection(&app, &initial);
    rendered_row(&mut app, Kind::Look(false))?;
    rendered_row(&mut app, Kind::Look(true))?;

    counter.count += 1;
    let mut updated = initial;
    updated.counter = Some(counter);
    updated.contents[1] = vec![player_trade::ContentsItem {
        item: counter,
        parent: None,
        name: "gold coin".into(),
    }];
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 1, TRADE, 1, 2, 1, &encode_artwork(&updated)?)?,
    )
    .await?;
    outbox.push(session.wait_for_events(DEADLINE).await?);
    app.update();
    assert_eq!(session.player_trade_state().as_ref(), Some(&updated));
    assert_projection(&app, &updated);
    // The offered item is the first of its contents and shows once.
    assert!(control(&mut app, Kind::Inspect(true, 0)).is_err());
    let offer = rendered_row(&mut app, Kind::Look(true))?;
    app.world_mut().trigger(Activate { entity: offer });
    let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
        return Err("native trade Look missing".into());
    };
    let look = player_trade::Intent::Look {
        trade_id: updated.trade_id.ok_or("missing trade id")?,
        counter_offer: true,
    };
    assert_eq!(command.intent, look);

    updated.look = "You see gold coins.".into();
    let send_reply = async {
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            command.command_type,
            player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT
        );
        assert_eq!(
            player_trade::decode_intent(command.payload).map_err(|error| format!("{error:?}"))?,
            look
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                2,
                command.command_id,
                CommandStatus::Accepted,
                &player_trade::ResultCode::Offered.payload(),
            )?,
        )
        .await?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 3, TRADE, 2, 3, 1, &encode_artwork(&updated)?)?,
        )
        .await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (response, replied) = tokio::join!(
        oteryn_client_runtime::player_trade::send(&mut session, &command),
        send_reply
    );
    replied?;
    outbox.push(session.take_events());
    outbox.bevy_trade_response(&response?);
    app.update();
    assert_projection(&app, &updated);
    rendered_row(&mut app, Kind::Look(true))?;
    assert!(commands.try_recv().is_err());

    // A replacement snapshot can remove unavailable artwork from the existing rows.
    updated
        .counter
        .as_mut()
        .ok_or("counter offer lost")?
        .appearance_id = None;
    updated.contents[1][0].item.appearance_id = None;
    let replacement = [wire::DomainSnapshot {
        domain_id: TRADE,
        revision: 4,
        snapshot_type: 1,
        payload: &encode_artwork(&updated)?,
    }];
    for frame in wire::encode_single_chunk_snapshot(1, 2, 4, &replacement)? {
        write_frame(&mut peer, &frame).await?;
    }
    outbox.push(session.wait_for_events(DEADLINE).await?);
    app.update();
    assert_projection(&app, &updated);
    assert!(rendered_row(&mut app, Kind::Look(true)).is_err());
    rendered_row(&mut app, Kind::Look(false))?;
    Ok(())
}

#[test]
fn gap_0590_player_trade_artwork_reaches_native_inspection() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let run = || -> TestResult {
                oteryn_client_runtime::ClientRuntime::new()?.block_on(exercise_trade_artwork())?
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "trade artwork test thread panicked")??;
    Ok(())
}

#[test]
fn gap_0590_player_trade_artwork_preserves_legacy_bytes() -> TestResult {
    let mut offered = player_trade::State {
        phase: 1,
        reason: 0,
        partner: Some(EntityRef {
            identity: [4; 16],
            generation: 1,
        }),
        own: Some(player_trade::Offer {
            definition: 17,
            count: 3,
            sub_type: 0,
            appearance_id: std::num::NonZeroU16::new(3031),
        }),
        ..Default::default()
    };
    let legacy = [
        18, 20, 10, 16, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 16, 1, 26, 6, 8, 17, 16, 3,
        24, 0, 40, 0, 48, 0, 56, 1, 64, 0, 74, 0, 82, 0,
    ];
    assert_eq!(
        player_trade::encode_state_negotiated(&offered, false, false)
            .map_err(|error| format!("{error:?}"))?,
        legacy,
    );
    offered.own.as_mut().ok_or("missing offer")?.appearance_id = None;
    assert_eq!(
        player_trade::decode_state_negotiated(&legacy, false, false)
            .map_err(|error| format!("{error:?}"))?,
        offered,
    );
    Ok(())
}

#[test]
fn player_trade_empty_wire_rejection_preserves_confirmed_offer() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let run = || -> TestResult {
                oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                    tokio::time::timeout(DEADLINE, async {
                        let initial = panel().state.ok_or("missing offer")?;
                        let payload = player_trade::encode_state(&initial)
                            .map_err(|error| format!("{error:?}"))?;
                        let (client, mut peer) = tokio::io::duplex(64 * 1024);
                        let caps = &[4, 6, player_trade::CAPABILITY_PLAYER_TRADE_V1];
                        let (joined, served) = tokio::join!(
                            Session::admit(
                                client,
                                Admission {
                                    appearance_items: None,
                                    schema_revision: 1,
                                    character_id: wire::CharacterId::decode(&self::id(4))?,
                                    admission_material: b"trade-refusal",
                                    client_build_id: "trade-refusal-test",
                                    supported_capabilities: caps,
                                    deadline: DEADLINE,
                                }
                            ),
                            serve_join(&mut peer, caps, &payload),
                        );
                        served?;
                        let mut session = joined?;
                        let (mut app, mut commands, outbox) = app()?;
                        outbox.bevy_trade_initialize(session.player_trade_state());
                        app.update();
                        for id in 1..=2 {
                            let entity = control(&mut app, Kind::Accept)?;
                            app.world_mut().trigger(Activate { entity });
                            let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
                                return Err("missing native trade Accept".into());
                            };
                            let reply = async {
                                let frame = read_frame(&mut peer).await?;
                                let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                                assert_eq!(
                                    (sent.command_id, sent.command_type),
                                    (id, player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT)
                                );
                                assert_eq!(
                                    player_trade::decode_intent(sent.payload)
                                        .map_err(|error| format!("{error:?}"))?,
                                    player_trade::Intent::Accept {
                                        trade_id: initial.trade_id.ok_or("missing trade ID")?
                                    },
                                );
                                write_frame(
                                    &mut peer,
                                    &wire::encode_command_result(
                                        1,
                                        id,
                                        id,
                                        CommandStatus::Rejected,
                                        &[],
                                    )?,
                                )
                                .await?;
                                Ok::<(), Box<dyn std::error::Error>>(())
                            };
                            let send = async {
                                Ok::<_, Box<dyn std::error::Error>>(
                                    oteryn_client_runtime::player_trade::send(
                                        &mut session,
                                        &command,
                                    )
                                    .await?,
                                )
                            };
                            let (response, ()) = tokio::try_join!(send, reply)?;
                            outbox.bevy_trade_response(&response);
                            app.update();
                            assert_projection(&app, &initial);
                            assert!(app.world_mut().query::<&Text>().iter(app.world()).any(
                                |text| {
                                    text.0
                                        .lines()
                                        .any(|line| line == "The server refused the trade action.")
                                }
                            ));
                        }
                        Ok::<(), Box<dyn std::error::Error>>(())
                    })
                    .await?
                })?
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "trade refusal test thread panicked")??;
    Ok(())
}
