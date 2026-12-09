//! Replays Task Board payloads captured from the PostgreSQL-backed composed dispatch.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::task_board::{DailyBountyClaim, FullIntent, TaskBoardStatus};
use oteryn_protocol_oteryn::{self as wire, task_board as board};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use tokio::sync::mpsc;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[
    1,
    board::CAPABILITY_TASK_BOARD_V1,
    board::full::CAPABILITY_WEEKLY_RESULTS_V1,
    board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
    board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1,
];

fn id(marker: u8) -> [u8; 16] {
    let mut value = [marker; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

async fn admit_peer(peer: &mut DuplexStream) -> Result<(), Error> {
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
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [0x11; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 200,
                floor: 0,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let frames = wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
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
        ],
    )?;
    for frame in frames {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn decode_hex(value: &str) -> Result<Vec<u8>, Error> {
    (0..value.len())
        .step_by(2)
        .map(|offset| Ok(u8::from_str_radix(&value[offset..offset + 2], 16)?))
        .collect()
}

async fn playback(
    mut peer: DuplexStream,
    observed: mpsc::Sender<()>,
    mut release: mpsc::Receiver<()>,
) -> Result<(), Error> {
    for (index, (kind, action, payload)) in RECORDING.iter().enumerate() {
        let id = u64::try_from(index)? + 1;
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        assert_eq!(envelope.message_type(), wire::MessageType::ClientCommand);
        let command = envelope.client_command(1)?;
        assert_eq!((command.command_id, command.command_type), (id, *kind));
        let request =
            board::full::decode_request(command.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(request.action, *action);
        assert_eq!(request.selection, 0);
        assert!(request.race.is_empty());
        observed.send(()).await?;
        release.recv().await.ok_or("client release")?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                id + 1,
                id,
                wire::CommandStatus::Accepted,
                &decode_hex(payload)?,
            )?,
        )
        .await?;
    }
    let close = read_frame(&mut peer).await;
    assert!(matches!(close, Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof));
    Ok(())
}

async fn await_panel(link: &PlayLink, predicate: impl Fn() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !predicate() {
            assert_ne!(
                link.task_board_panel().status,
                TaskBoardStatus::SessionEnded
            );
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn task_board_replays_weekly_reset_daily_claim_and_paid_reroll_without_stale_pending()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (client, mut peer) = tokio::io::duplex(64 * 1024);
                let ((), session) = tokio::try_join!(admit_peer(&mut peer), async {
                    Ok::<_, Error>(
                        Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: wire::CharacterId::decode(&id(4))?,
                                admission_material: b"p04-recorded",
                                client_build_id: "p04-recorded",
                                supported_capabilities: CAPS,
                                deadline: DEADLINE,
                            },
                        )
                        .await?,
                    )
                })?;
                let (observed, mut request_sent) = mpsc::channel(1);
                let (release, released) = mpsc::channel(1);
                let peer = tokio::spawn(playback(peer, observed, released));
                let (link, commands, events) = play_channel();
                let task = tokio::spawn(run_session(session, commands, events));
                await_panel(&link, || link.task_board_panel().selected).await?;

                let mut prior = None;
                for (intent, points, seals, tokens, claim_state, refusal) in [
                    (FullIntent::Refresh, 0, 0, 0, DailyBountyClaim::Available, 0),
                    (
                        FullIntent::Refresh,
                        50,
                        2,
                        0,
                        DailyBountyClaim::Available,
                        0,
                    ),
                    (
                        FullIntent::ClaimDailyBountyToken,
                        50,
                        2,
                        1,
                        DailyBountyClaim::AlreadyClaimed,
                        0,
                    ),
                    (
                        FullIntent::Reroll,
                        50,
                        2,
                        0,
                        DailyBountyClaim::AlreadyClaimed,
                        0,
                    ),
                    (
                        FullIntent::Reroll,
                        50,
                        2,
                        0,
                        DailyBountyClaim::AlreadyClaimed,
                        4,
                    ),
                ] {
                    link.task_board_full_request(intent.clone());
                    tokio::time::timeout(DEADLINE, request_sent.recv())
                        .await?
                        .ok_or("sent command")?;
                    assert!(link.task_board_panel().pending);
                    link.task_board_full_request(intent);
                    release.send(()).await?;
                    await_panel(&link, || !link.task_board_panel().pending).await?;
                    let panel = link.task_board_panel();
                    let reply = panel.weekly.ok_or("full Task Board reply")?;
                    assert_eq!(
                        (reply.points, reply.soulseals, reply.bounty.rerolls),
                        (points, seals, tokens)
                    );
                    assert_eq!(reply.refusal, refusal);
                    if refusal != 0 {
                        assert_eq!(
                            panel.status,
                            TaskBoardStatus::Refused {
                                command_id: Some(5),
                                code: Some(4)
                            }
                        );
                        let previous = prior.ok_or("pre-refusal board")?;
                        assert_eq!(
                            reply,
                            board::full::Reply {
                                refusal,
                                ..previous
                            }
                        );
                        break;
                    }
                    assert_eq!(panel.status, TaskBoardStatus::Idle);
                    assert_eq!(link.task_board_panel().daily_bounty_claim(), claim_state);
                    prior = Some(reply);
                }
                drop(link);
                tokio::time::timeout(DEADLINE, task).await??;
                tokio::time::timeout(DEADLINE, peer).await???;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "Task Board playback thread panicked")?
}
