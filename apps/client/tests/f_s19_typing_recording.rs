use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::player_typing::TypingIndicator;
use oteryn_protocol_oteryn::world_object::encode_world_object_overlay_snapshot;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    encode_world_spatial_entities_snapshot,
};
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, ServerResumeAcceptedValue,
    WorldId, encode_server_accepted, encode_server_resume_accepted, encode_single_chunk_snapshot,
    encode_state_delta,
};
use oteryn_session::{Admission, CharacterId, Recovery, Session, read_frame, write_frame};
use std::error::Error;
use std::num::NonZeroU64;
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);
const SELECTED: &[u32] = &[6, 7, 233];
const SPEAKER: [u8; 16] = [7; 16];

// CHAT typing delta payloads from the wire trace. Only the envelope sequence and
// generation change when replaying the trace over a replacement connection.
const START: &[u8] = &[
    0x0a, 0x10, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 0x10, 3, 0x18, 1,
];
const STOP: &[u8] = &[
    0x0a, 0x10, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 0x10, 3, 0x18, 0,
];

#[test]
fn recorded_start_displays_the_speaker_and_stop_clears_the_indicator() -> TestResult {
    on_play_thread(async {
        let (mut session, mut peer) = admit().await?;
        let (link, _, outbox) = play_channel();
        outbox.push(session.take_events());

        typing(&mut peer, 1, 2, 0, START).await?;
        outbox.push(session.wait_for_events(DEADLINE).await?);
        assert_eq!(link.player_typing_panel().indicators, [indicator()?]);

        typing(&mut peer, 1, 3, 1, STOP).await?;
        outbox.push(session.wait_for_events(DEADLINE).await?);
        assert!(link.player_typing_panel().indicators.is_empty());
        Ok(())
    })
}

#[test]
fn resumed_snapshot_clears_lost_stop_and_ignores_a_predecessor_start() -> TestResult {
    on_play_thread(async {
        let (mut session, mut peer) = admit().await?;
        let (link, commands, outbox) = play_channel();
        outbox.push(session.take_events());
        typing(&mut peer, 1, 2, 0, START).await?;
        outbox.push(session.wait_for_events(DEADLINE).await?);
        assert_eq!(link.player_typing_panel().indicators, [indicator()?]);
        let continuity = session.disconnect();
        drop(peer);

        let (stream, mut replacement) = tokio::io::duplex(16 * 1024);
        let recovery_server = async {
            read_frame(&mut replacement).await?;
            write_frame(
                &mut replacement,
                &encode_server_resume_accepted(&ServerResumeAcceptedValue {
                    game_session_id: GameSessionId::decode(&uuid(1))?,
                    connection_generation: 2,
                    current_server_sequence: 3,
                    next_command_id: 1,
                    schema_revision: 1,
                    selected_capabilities: SELECTED,
                })?,
            )
            .await?;
            snapshot(&mut replacement, 2, 3).await
        };
        let (session, server) = tokio::join!(
            Session::resume(
                stream,
                continuity,
                Recovery {
                    reconnect_material: b"recorded-reconnect-proof",
                    schema_revision: 1,
                    client_build_id: "s19-recording",
                    deadline: DEADLINE,
                    appearance_items: None,
                }
            ),
            recovery_server
        );
        server?;
        let session = session?;
        let drive = async {
            while !link.player_typing_panel().selected {
                tokio::task::yield_now().await;
            }
            assert!(link.player_typing_panel().indicators.is_empty());

            typing(&mut replacement, 2, 4, 0, START).await?;
            while link.player_typing_panel().indicators.is_empty() {
                tokio::task::yield_now().await;
            }
            assert_eq!(link.player_typing_panel().indicators, [indicator()?]);
            typing(&mut replacement, 2, 5, 1, STOP).await?;
            while !link.player_typing_panel().indicators.is_empty() {
                tokio::task::yield_now().await;
            }

            // The stale generation fails closed even though its sequence and CHAT
            // revision would be valid for the replacement connection.
            typing(&mut replacement, 1, 6, 2, START).await
        };
        let ((), driven) = tokio::time::timeout(DEADLINE, async {
            tokio::join!(Box::pin(run_session(session, commands, outbox)), drive)
        })
        .await?;
        driven?;
        assert!(link.player_typing_panel().indicators.is_empty());
        Ok(())
    })
}

fn on_play_thread(test: impl Future<Output = TestResult> + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(test)
        })?
        .join()
        .map_err(|_| "S19 play thread panicked")?
}

async fn admit() -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (stream, mut peer) = tokio::io::duplex(16 * 1024);
    let admission = Admission {
        character_id: CharacterId::decode(&uuid(4))?,
        admission_material: b"s19-recording",
        schema_revision: 1,
        client_build_id: "s19-recording",
        supported_capabilities: SELECTED,
        deadline: DEADLINE,
        appearance_items: None,
    };
    let server = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id: GameSessionId::decode(&uuid(1))?,
                world_id: WorldId::decode(&uuid(2))?,
                channel_id: ChannelId::decode(&uuid(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: SELECTED,
            })?,
        )
        .await?;
        snapshot(&mut peer, 1, 1).await
    };
    let (session, served) = tokio::join!(Session::admit(stream, admission), server);
    served?;
    Ok((session?, peer))
}

async fn snapshot(peer: &mut DuplexStream, generation: u64, sequence: u64) -> TestResult {
    let position = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let player = |identity| WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity,
            generation: 3,
        },
        position,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let own_identity = [1; 16];
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [2; 32],
        actor_position: position,
        own_identity,
        entities: vec![player(own_identity), player(SPEAKER)],
    })
    .map_err(|error| format!("spatial snapshot: {error:?}"))?;
    let overlay = encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay snapshot: {error:?}"))?;
    for frame in encode_single_chunk_snapshot(
        generation,
        1,
        sequence,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 0,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 0,
                snapshot_type: 1,
                payload: &overlay,
            },
            DomainSnapshot {
                domain_id: 12,
                revision: 0,
                snapshot_type: 1,
                payload: &[],
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn typing(
    peer: &mut DuplexStream,
    generation: u64,
    sequence: u64,
    revision: u64,
    recorded: &[u8],
) -> TestResult {
    write_frame(
        peer,
        &encode_state_delta(
            generation,
            sequence,
            12,
            revision,
            revision + 1,
            4,
            recorded,
        )?,
    )
    .await?;
    Ok(())
}

fn uuid(id: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, id, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, id,
    ]
}

fn indicator() -> TestResult<TypingIndicator> {
    Ok(TypingIndicator {
        identity: SPEAKER,
        generation: NonZeroU64::new(3).ok_or("speaker generation")?,
    })
}
