use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEvent, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::world_map::{
    MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewDelta,
    WorldMapViewSnapshot, encode_world_map_delta, encode_world_map_snapshot,
};
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition,
    WorldSpatialObservation, decode_step_intent, encode_step_result, encode_world_spatial,
};
use oteryn_protocol_oteryn::{
    ChannelId, CommandStatus, DomainSnapshot, FoundationProtocolError, GameSessionId,
    ServerAcceptedValue, WorldId, decode_wire_envelope, encode_command_result,
    encode_server_accepted, encode_snapshot, encode_state_delta,
};
use oteryn_renderer::{QuadInstance, TileCoord};
use oteryn_session::{Admission, CharacterId, Session, SessionError, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const JOIN: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};
const WALK: ActorPosition = ActorPosition { x: 101, ..JOIN };
const LANDING: ActorPosition = ActorPosition {
    x: 103,
    floor: 8,
    ..JOIN
};

fn id(last: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, last,
    ]
}

fn tile(position: ActorPosition) -> MapTile {
    MapTile {
        position,
        items: vec![MapItem {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            origin: MapOrigin::DisplayOnly,
            count: 1,
            sub_type: 0,
            appearance_id: 0,
        }],
        more: false,
        ground_speed: 150,
    }
}

fn header(origin: ActorPosition) -> MapViewHeader {
    MapViewHeader {
        origin,
        first_visible_floor: origin.floor,
        content_generation: [7; 32],
        bundle_digest: [8; 32],
        reset_epoch: 1,
    }
}

fn map_payload(origin: ActorPosition, tiles: Vec<MapTile>) -> Result<Vec<u8>, Error> {
    encode_world_map_snapshot(&WorldMapViewSnapshot {
        header: header(origin),
        tiles,
    })
    .map_err(|error| format!("map recording: {error:?}").into())
}

fn transfer(
    generation: u64,
    id: u64,
    sequence: u64,
    origin: ActorPosition,
    map: &[u8],
) -> Result<Vec<Vec<u8>>, Error> {
    let spatial = encode_world_spatial(&WorldSpatialObservation {
        actor_position: origin,
        content_generation: [7; 32],
    });
    Ok(encode_snapshot(
        generation,
        id,
        sequence,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: id,
                snapshot_type: 1,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 17,
                revision: id,
                snapshot_type: 1,
                payload: map,
            },
        ],
    )?)
}

async fn joined(
    initial: &[u8],
) -> Result<(Session<tokio::io::DuplexStream>, tokio::io::DuplexStream), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let send = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id: GameSessionId::decode(&id(1))?,
                world_id: WorldId::decode(&id(2))?,
                channel_id: ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: &[18],
            })?,
        )
        .await?;
        for frame in transfer(1, 1, 0, JOIN, initial)? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Error>(())
    };
    let (session, sent) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(4))?,
                admission_material: b"world-view-recording",
                client_build_id: "world-view-test",
                supported_capabilities: &[18],
                deadline: DEADLINE,
            }
        ),
        send
    );
    sent?;
    Ok((session?, peer))
}

fn run(
    case: impl std::future::Future<Output = Result<(), Error>> + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, case).await? })
        })?
        .join()
        .map_err(|_| "world-view test thread panicked")?
}

fn has_quad(view: &PlayView, position: ActorPosition) -> bool {
    let screen = view
        .scene()
        .view()
        .tile_to_screen(TileCoord::new(position.x, position.y));
    view.scene()
        .sprites()
        .instances()
        .iter()
        .any(|quad| quad.position == screen)
}

async fn apply_map(
    link: &oteryn_client::play::PlayLink,
    view: &mut PlayView,
) -> Result<Box<WorldMapViewSnapshot>, Error> {
    loop {
        match link.poll() {
            Some(PlayEvent::Pushed(mut pushed)) => {
                view.apply_pushed(&pushed)?;
                if let Some(map) = pushed.map.take() {
                    return Ok(map);
                }
            }
            Some(PlayEvent::Stepped(outcome)) => view.apply(&outcome)?,
            Some(PlayEvent::Ended(_)) => {
                return Err("client ended before publishing the map".into());
            }
            Some(_) | None => tokio::task::yield_now().await,
        }
    }
}

#[test]
fn replayed_join_walk_and_floor_shift_replace_viewport_geometry() -> Result<(), Error> {
    run(async {
        let west = ActorPosition {
            x: JOIN.x - 8,
            ..JOIN
        };
        let old = ActorPosition {
            y: JOIN.y - 3,
            ..JOIN
        };
        let east = ActorPosition {
            x: WALK.x + 9,
            ..WALK
        };
        let landing_detail = ActorPosition {
            y: LANDING.y + 3,
            ..LANDING
        };
        let entering = ActorPosition {
            x: WALK.x + 3,
            y: WALK.y - 2,
            ..WALK
        };
        let initial = map_payload(JOIN, vec![tile(old), tile(west)])?;
        let delta = encode_world_map_delta(
            &header(JOIN),
            &WorldMapViewDelta {
                header: header(WALK),
                tiles: vec![tile(entering), tile(east)],
                cleared: vec![],
            },
        )
        .map_err(|error| format!("walk recording: {error:?}"))?;
        let movement = encode_state_delta(1, 3, 17, 1, 2, 1, &delta)?;
        let spatial = encode_state_delta(
            1,
            2,
            1,
            1,
            2,
            1,
            &encode_world_spatial(&WorldSpatialObservation {
                content_generation: [7; 32],
                actor_position: WALK,
            }),
        )?;
        let replacement = transfer(
            1,
            3,
            4,
            LANDING,
            &map_payload(LANDING, vec![tile(landing_detail)])?,
        )?;

        let (session, mut peer) = joined(&initial).await?;
        let mut view = PlayView::from_join(session.join_snapshot())?;
        view.set_live_map(&session.world_map_snapshot().ok_or("join map")?)?;
        assert_eq!(view.map_center(), (100, 200, 7));
        assert!(has_quad(&view, old));
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));
        link.request(StepDir::East);
        let request = read_frame(&mut peer).await?;
        let command = decode_wire_envelope(&request)?.client_command(1)?;
        assert_eq!(command.command_id, 1);
        assert_eq!(command.command_type, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT);
        assert_eq!(decode_step_intent(command.payload), Ok(StepDirection::East));
        let result = encode_command_result(
            1,
            1,
            command.command_id,
            CommandStatus::Accepted,
            &encode_step_result(StepDisposition::Moved),
        )?;
        write_frame(&mut peer, &result).await?;
        write_frame(&mut peer, &spatial).await?;
        write_frame(&mut peer, &movement).await?;
        let walked = apply_map(&link, &mut view).await?;
        assert_eq!(walked.header.origin, WALK);
        assert_eq!(view.map_center(), (101, 200, 7));
        // Crystal 201189f8, src/server/network/protocol/protocolgame.cpp:1815-1836.
        assert_eq!(walked.tiles, vec![tile(old), tile(entering), tile(east)]);
        assert!(
            has_quad(&view, old),
            "retained geometry vanished during the walk"
        );
        assert!(has_quad(&view, entering), "new geometry was not drawn");

        for frame in replacement {
            write_frame(&mut peer, &frame).await?;
        }
        assert_eq!(apply_map(&link, &mut view).await?.header.origin, LANDING);
        assert_eq!(view.map_center(), (103, 200, 8));
        assert!(has_quad(&view, landing_detail));
        assert!(!has_quad(&view, old));
        assert!(!has_quad(&view, entering));
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn malformed_replacement_preserves_the_published_scene() -> Result<(), Error> {
    run(async {
        let initial = map_payload(JOIN, vec![tile(ActorPosition { y: 198, ..JOIN })])?;
        let (mut session, mut peer) = joined(&initial).await?;
        let map = session.world_map_snapshot().ok_or("join map")?;
        let mut view = PlayView::from_join(session.join_snapshot())?;
        view.set_live_map(&map)?;
        let before: Vec<QuadInstance> = view.scene().sprites().instances().to_vec();
        let (link, _, outbox) = play_channel();
        let mut malformed = map_payload(LANDING, vec![tile(LANDING)])?;
        malformed.extend_from_slice(&[0x18, 1]); // Unknown snapshot field.
        for frame in transfer(1, 2, 1, LANDING, &malformed)? {
            write_frame(&mut peer, &frame).await?;
        }
        assert!(matches!(
            session.wait_for_events(DEADLINE).await,
            Err(SessionError::Protocol(
                FoundationProtocolError::MalformedEnvelope
            ))
        ));
        assert_eq!(session.world_map_snapshot(), Some(map));
        outbox.push(session.take_events());
        assert!(link.poll().is_none());
        assert_eq!(view.map_center(), (100, 200, 7));
        assert_eq!(view.scene().sprites().instances(), before);
        Ok(())
    })
}

#[test]
fn reconnect_after_lost_floor_commit_installs_only_the_new_generation_map() -> Result<(), Error> {
    use oteryn_protocol_oteryn::{ServerResumeAcceptedValue, encode_server_resume_accepted};
    use oteryn_session::Recovery;

    run(async {
        let old = ActorPosition {
            x: 99,
            y: 198,
            ..JOIN
        };
        let new = ActorPosition {
            x: 104,
            y: 202,
            ..LANDING
        };
        let initial = map_payload(JOIN, vec![tile(old)])?;
        let landing = map_payload(LANDING, vec![tile(new)])?;
        let (mut session, mut peer) = joined(&initial).await?;
        let prior = session.world_map_snapshot().ok_or("old floor")?;
        let mut view = PlayView::from_join(session.join_snapshot())?;
        view.set_live_map(&prior)?;
        let mut frames = transfer(1, 2, 1, LANDING, &landing)?;
        let lost_commit = frames.pop().ok_or("replacement commit")?;
        for frame in frames {
            write_frame(&mut peer, &frame).await?;
        }
        drop(peer);
        assert!(matches!(
            session.wait_for_events(DEADLINE).await,
            Err(SessionError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof
        ));
        assert_eq!(session.world_map_snapshot(), Some(prior));
        assert!(session.take_events().is_empty());
        assert_eq!(view.map_center(), (100, 200, 7));
        assert!(has_quad(&view, old));

        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let send = async {
            let request = read_frame(&mut peer).await?;
            let envelope = decode_wire_envelope(&request)?;
            let resume = envelope.client_resume()?;
            assert_eq!(resume.game_session_id, GameSessionId::decode(&id(1))?);
            assert_eq!(resume.last_applied_server_sequence, 0);
            write_frame(
                &mut peer,
                &encode_server_resume_accepted(&ServerResumeAcceptedValue {
                    game_session_id: GameSessionId::decode(&id(1))?,
                    connection_generation: 2,
                    current_server_sequence: 1,
                    next_command_id: 1,
                    schema_revision: 1,
                    selected_capabilities: &[18],
                })?,
            )
            .await?;
            for frame in transfer(2, 3, 1, LANDING, &landing)? {
                write_frame(&mut peer, &frame).await?;
            }
            Ok::<_, Error>(())
        };
        let (session, sent) = tokio::join!(
            Session::resume(
                client,
                session.disconnect(),
                Recovery {
                    reconnect_material: b"world-view-resume",
                    schema_revision: 1,
                    client_build_id: "world-view-test",
                    deadline: DEADLINE,
                    appearance_items: None,
                }
            ),
            send
        );
        sent?;
        let mut session = session?;
        let map = session.world_map_snapshot().ok_or("resumed floor")?;
        assert_eq!(map.header.origin, LANDING);
        assert_eq!(map.tiles, vec![tile(new)]);
        view.set_live_map(&map)?;
        assert_eq!(view.map_center(), (103, 200, 8));
        assert!(has_quad(&view, new));
        assert!(!has_quad(&view, old));

        write_frame(&mut peer, &lost_commit).await?;
        assert!(matches!(
            session.wait_for_events(DEADLINE).await,
            Err(SessionError::ConnectionGenerationMismatch {
                expected: 2,
                actual: 1
            })
        ));
        assert_eq!(session.world_map_snapshot(), Some(map));
        assert!(session.take_events().is_empty());
        Ok(())
    })
}

#[test]
fn invalid_item_handle_delta_cannot_replace_the_published_tile() -> Result<(), Error> {
    run(async {
        let old = ActorPosition { y: 198, ..JOIN };
        let initial = map_payload(JOIN, vec![tile(old)])?;
        let (mut session, mut peer) = joined(&initial).await?;
        let map = session.world_map_snapshot().ok_or("join map")?;
        let mut view = PlayView::from_join(session.join_snapshot())?;
        view.set_live_map(&map)?;
        let (link, _, outbox) = play_channel();
        let mut replacement = tile(old);
        replacement.items[0].origin = MapOrigin::Handle(111_u64.try_into()?);
        let mut invalid = encode_world_map_delta(
            &header(JOIN),
            &WorldMapViewDelta {
                header: header(JOIN),
                tiles: vec![replacement],
                cleared: vec![],
            },
        )
        .map_err(|error| format!("handle recording: {error:?}"))?;
        // Replace the single-byte protobuf handle with zero without changing any framing.
        let field = invalid
            .windows(2)
            .position(|bytes| bytes == [0x28, 111])
            .ok_or("handle field")?;
        invalid[field + 1] = 0;
        write_frame(&mut peer, &encode_state_delta(1, 1, 17, 1, 2, 1, &invalid)?).await?;
        assert!(matches!(
            session.wait_for_events(DEADLINE).await,
            Err(SessionError::Protocol(
                FoundationProtocolError::StateRevisionMismatch
            ))
        ));
        assert_eq!(session.world_map_snapshot(), Some(map));
        outbox.push(session.take_events());
        assert!(link.poll().is_none());
        assert!(has_quad(&view, old));
        Ok(())
    })
}
