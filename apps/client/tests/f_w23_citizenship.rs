use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEvent, PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_V1, ChatLine, DELTA_TYPE_CHAT_LINE_V1, SNAPSHOT_TYPE_CHAT_V1, STATE_DOMAIN_CHAT,
};
use oteryn_protocol_oteryn::world_object::{
    SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1, STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
    encode_world_object_overlay_snapshot,
};
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, DELTA_TYPE_WORLD_SPATIAL_V1, SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection, StepDisposition, WorldSpatialObservation,
    encode_step_result, encode_world_spatial,
};
use oteryn_protocol_oteryn::{
    ChannelId, CommandStatus, DomainSnapshot, GameSessionId, MessageType, ServerAcceptedValue,
    WorldId, decode_wire_envelope, encode_command_result, encode_server_accepted,
    encode_single_chunk_snapshot, encode_state_delta,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const WAIT: Duration = Duration::from_secs(5);
const START: ActorPosition = ActorPosition {
    x: 2,
    y: 11,
    floor: 7,
};
const TEMPLE: ActorPosition = ActorPosition {
    x: 8,
    y: 11,
    floor: 7,
};
const TEXT: &str = "You are now a citizen of Carlin.";
// StateDelta payloads captured by the dispatch PostgreSQL wire citizenship case.
const PRIVATE_LINE: &[u8] = b"\x08\x02\x22\x04Game\x3a\x20You are now a citizen of Carlin.";
const TEMPLE_POSITION: &[u8] = &[
    10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155, 239, 8,
    251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 6, 8, 16, 16, 22, 24, 14,
];
const CONTENT_GENERATION: [u8; 32] = [
    81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155, 239, 8, 251, 192,
    11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191,
];

fn id(last: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 0, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, last,
    ]
}

async fn peer(
    mut stream: DuplexStream,
    return_to_temple: tokio::sync::oneshot::Receiver<()>,
) -> TestResult {
    read_frame(&mut stream).await?;
    write_frame(
        &mut stream,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&id(1))?,
            world_id: WorldId::decode(&id(2))?,
            channel_id: ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &[CAPABILITY_CHAT_V1],
        })?,
    )
    .await?;
    for frame in encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                payload: &encode_world_spatial(&WorldSpatialObservation {
                    content_generation: CONTENT_GENERATION,
                    actor_position: START,
                }),
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &encode_world_object_overlay_snapshot(&[])
                    .map_err(|error| format!("{error:?}"))?,
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_CHAT,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_CHAT_V1,
                payload: &[],
            },
        ],
    )? {
        write_frame(&mut stream, &frame).await?;
    }
    loop {
        let bytes = read_frame(&mut stream).await?;
        let frame = decode_wire_envelope(&bytes)?;
        if frame.message_type() == MessageType::ClientCommand {
            let command = frame.client_command(1)?;
            assert_eq!(command.command_id, 1);
            assert_eq!(command.command_type, 1);
            assert_eq!(
                oteryn_protocol_oteryn::world_spatial::decode_step_intent(command.payload),
                Ok(StepDirection::East)
            );
            break;
        }
    }
    let result = encode_command_result(
        1,
        2,
        1,
        CommandStatus::Accepted,
        &encode_step_result(StepDisposition::Moved),
    )?;
    write_frame(&mut stream, &result).await?;
    write_frame(
        &mut stream,
        &encode_state_delta(
            1,
            3,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            1,
            2,
            DELTA_TYPE_WORLD_SPATIAL_V1,
            TEMPLE_POSITION,
        )?,
    )
    .await?;
    write_frame(
        &mut stream,
        &encode_state_delta(
            1,
            4,
            STATE_DOMAIN_CHAT,
            1,
            2,
            DELTA_TYPE_CHAT_LINE_V1,
            PRIVATE_LINE,
        )?,
    )
    .await?;
    write_frame(
        &mut stream,
        &encode_state_delta(
            1,
            5,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            2,
            3,
            DELTA_TYPE_WORLD_SPATIAL_V1,
            &encode_world_spatial(&WorldSpatialObservation {
                content_generation: CONTENT_GENERATION,
                actor_position: ActorPosition { x: 9, ..TEMPLE },
            }),
        )?,
    )
    .await?;
    return_to_temple.await?;
    write_frame(
        &mut stream,
        &encode_state_delta(
            1,
            6,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            3,
            4,
            DELTA_TYPE_WORLD_SPATIAL_V1,
            TEMPLE_POSITION,
        )?,
    )
    .await?;
    let mut acknowledgements = Vec::new();
    stream.read_to_end(&mut acknowledgements).await?;
    Ok(())
}

async fn event(link: &PlayLink) -> PlayEvent {
    loop {
        if let Some(event) = link.poll() {
            return event;
        }
        tokio::task::yield_now().await;
    }
}

#[test]
fn f_w23_private_citizenship_confirmation_and_temple_return_reach_play_view() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                tokio::time::timeout(WAIT, async {
                    let (client, server) = tokio::io::duplex(64 * 1024);
                    let (return_to_temple, moved_away) = tokio::sync::oneshot::channel();
                    let peer = tokio::spawn(peer(server, moved_away));
                    let session = Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: CharacterId::decode(&id(4))?,
                            admission_material: b"w23-client-fixture",
                            client_build_id: "w23-client-test",
                            supported_capabilities: &[CAPABILITY_CHAT_V1],
                            deadline: WAIT,
                        },
                    )
                    .await?;
                    let mut view = PlayView::from_join(session.join_snapshot())?;
                    let (link, commands, outbox) = play_channel();
                    // Queue the step before the session starts: admission refuses steps while it
                    // initializes, and on this multi-thread runtime it runs in parallel with us.
                    link.request(StepDir::East);
                    let session_task = tokio::spawn(run_session(session, commands, outbox));
                    let mut stepped = false;
                    let mut away = false;
                    while !(stepped && away) {
                        match event(&link).await {
                            PlayEvent::Stepped(outcome) => {
                                assert_eq!(outcome.disposition, StepDisposition::Moved);
                                view.apply(&outcome)?;
                                assert_eq!(view.own(), TileCoord::new(TEMPLE.x, TEMPLE.y));
                                stepped = true;
                            }
                            PlayEvent::Pushed(push) => {
                                view.apply_pushed(&push)?;
                                away |= view.own() == TileCoord::new(9, 11);
                            }
                            PlayEvent::Ended(reason) => {
                                return Err(
                                    format!("client ended before citizenship: {reason:?}").into()
                                );
                            }
                            _ => {}
                        }
                    }
                    // The session publishes the chat panel apart from the moves.
                    while link.chat_panel().lines.is_empty() {
                        tokio::task::yield_now().await;
                    }
                    assert_eq!(
                        link.chat_panel().lines,
                        [ChatLine::Private {
                            speaker_name: "Game".into(),
                            text: TEXT.into(),
                        }]
                    );
                    return_to_temple
                        .send(())
                        .map_err(|_| "wire peer exited before temple return")?;
                    loop {
                        match event(&link).await {
                            PlayEvent::Pushed(push) if push.own.is_some() => {
                                view.apply_pushed(&push)?;
                                assert_eq!(view.own(), TileCoord::new(TEMPLE.x, TEMPLE.y));
                                assert_eq!(view.floor(), TEMPLE.floor);
                                break;
                            }
                            PlayEvent::Ended(reason) => {
                                return Err(format!(
                                    "client ended before temple return: {reason:?}"
                                )
                                .into());
                            }
                            _ => {}
                        }
                    }
                    drop(link);
                    session_task.await?;
                    peer.await??;
                    Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                })
                .await
            })???;
            Ok(())
        })?
        .join()
        .map_err(|_| "W23 client wire thread panicked")??;
    Ok(())
}
