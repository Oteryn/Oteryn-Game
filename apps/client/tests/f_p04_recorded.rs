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
                    if points == 0 {
                        assert_eq!(reply.period, 20_766);
                        assert_eq!(
                            (reply.weekly.pending_points, reply.weekly.pending_soulseals),
                            (50, 2)
                        );
                        assert!(reply.weekly_results.is_none());
                    } else {
                        assert_eq!(reply.period, 20_773);
                        assert!(!reply.weekly.started);
                        assert_eq!(
                            reply.weekly_results,
                            Some(board::full::WeeklyResults {
                                period: 20_766,
                                points: 50,
                                soulseals: 2,
                            })
                        );
                    }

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

// CommandResult payloads captured by the live dispatch PostgreSQL case
// task_board_weekly_kill_awards_recalculate_across_level_up_before_monday_settlement.
// Playback assigns consecutive ordinals within its own admitted session.
const RECORDING: [(u32, u8, &str); 5] = [
    (
        89,
        4,
        concat!(
            "0800109ea201180020002800328d02080110001800200128ff8c0a30ff8c0a383240024a230a1d6f746572796e3a6372",
            "6561747572652e706f69736f6e5f737069646572103818384a1e0a186f746572796e3a63726561747572652e63617665",
            "5f726174103318004a240a1e6f746572796e3a63726561747572652e63686f636f6c6174655f626c6f62106218004a21",
            "0a1b6f746572796e3a63726561747572652e77696e7465725f776f6c66105118004a190a136f746572796e3a63726561",
            "747572652e626174104918004a080a0010e80718e8075209088161103218002000520a08d7c601103218002000520908",
            "8b49103218002000520a08f5f401101418002000520a08b9a401101418002000520a08b09f011032180020003a3a0800",
            "100018002000280030d0a6c5d7064a06080112001a004a06080012001a004a06080012001a004a06080012001a004a06",
            "080012001a00580042060800100018054206080010001805420608001000180542060800100018054a110800100218a0",
            "8d0620f30e2800300038004a110801100218b8910220f30e2800300138004a110802100218b8910220f30e2800300238",
            "004a110803100218a08d0620820a2800300038004a110804100218b8910220820a2800300138004a110805100218b891",
            "0220820a2800300238004a110806100118e8ec0820f40e2800300038004a110807100118e8ec0820f50e280030003800",
            "4a110808100118e8ec0820f60e2800300038004a110809100118e8ec0820810a2800300038004a12080a100018d89e08",
            "20919f022800300038004a12080b100018f8c90420e9f5012800300038004a12080c10001880f10420f1ff0128003000",
            "38004a12080d10001880f10420f4ff012800300038004a12080e10001880f104208c9f022800300038004a12080f1000",
            "18d08603208d9f022800300038004a110810100018987520f0ff012800300038004a110811100018987520f3ff012800",
            "300038004a110812100018b81720f2ff012800300038004a110813100018b81720efff012800300038004a1208141000",
            "18fca402209681022800300038004a120815100018fca40220af81022800300038004a140816100318b89102209b8002",
            "289c8002300038004a0e0817100418642000280030003800",
        ),
    ),
    (
        89,
        4,
        concat!(
            "080010a5a2011832200028023210080010001800200128003000380040003a3a0800100018002000280030d09bead706",
            "4a06080112001a004a06080012001a004a06080012001a004a06080012001a004a06080012001a005800420608001000",
            "18054206080010001805420608001000180542060800100018054a110800100218a08d0620f30e2800300038004a1108",
            "01100218b8910220f30e2800300138004a110802100218b8910220f30e2800300238004a110803100218a08d0620820a",
            "2800300038004a110804100218b8910220820a2800300138004a110805100218b8910220820a2800300238004a110806",
            "100118e8ec0820f40e2800300038004a110807100118e8ec0820f50e2800300038004a110808100118e8ec0820f60e28",
            "00300038004a110809100118e8ec0820810a2800300038004a12080a100018d89e0820919f022800300038004a12080b",
            "100018f8c90420e9f5012800300038004a12080c10001880f10420f1ff012800300038004a12080d10001880f10420f4",
            "ff012800300038004a12080e10001880f104208c9f022800300038004a12080f100018d08603208d9f02280030003800",
            "4a110810100018987520f0ff012800300038004a110811100018987520f3ff012800300038004a110812100018b81720",
            "f2ff012800300038004a110813100018b81720efff012800300038004a120814100018fca40220968102280030003800",
            "4a120815100018fca40220af81022800300038004a140816100318b89102209b8002289c8002300038004a0e08171004",
            "186420002800300038005208089ea20110321802",
        ),
    ),
    (
        6319,
        20,
        concat!(
            "080010a5a2011832200028023210080010001800200128003000380040003a3a0800100018002000280130d0beefd706",
            "4a06080112001a004a06080012001a004a06080012001a004a06080012001a004a06080012001a005801420608001000",
            "18054206080010001805420608001000180542060800100018054a110800100218a08d0620f30e2800300038004a1108",
            "01100218b8910220f30e2800300138004a110802100218b8910220f30e2800300238004a110803100218a08d0620820a",
            "2800300038004a110804100218b8910220820a2800300138004a110805100218b8910220820a2800300238004a110806",
            "100118e8ec0820f40e2800300038004a110807100118e8ec0820f50e2800300038004a110808100118e8ec0820f60e28",
            "00300038004a110809100118e8ec0820810a2800300038004a12080a100018d89e0820919f022800300038004a12080b",
            "100018f8c90420e9f5012800300038004a12080c10001880f10420f1ff012800300038004a12080d10001880f10420f4",
            "ff012800300038004a12080e10001880f104208c9f022800300038004a12080f100018d08603208d9f02280030003800",
            "4a110810100018987520f0ff012800300038004a110811100018987520f3ff012800300038004a110812100018b81720",
            "f2ff012800300038004a110813100018b81720efff012800300038004a120814100018fca40220968102280030003800",
            "4a120815100018fca40220af81022800300038004a140816100318b89102209b8002289c8002300038004a0e08171004",
            "186420002800300038005208089ea20110321802",
        ),
    ),
    (
        89,
        11,
        concat!(
            "080010a5a2011832200028023210080010001800200128003000380040003aa9010801100018002000280030d0beefd7",
            "063a210a166f746572796e3a63726561747572652e626164676572106118fa01200328003a2a0a1f6f746572796e3a63",
            "726561747572652e636f727275707465645f67686f7374103d188d0b200328003a1e0a136f746572796e3a6372656174",
            "7572652e626174103a18f403200328004a06080112001a004a06080012001a004a06080012001a004a06080012001a00",
            "4a06080012001a00580142060800100018054206080010001805420608001000180542060800100018054a1108001002",
            "18a08d0620f30e2800300038004a110801100218b8910220f30e2800300138004a110802100218b8910220f30e280030",
            "0238004a110803100218a08d0620820a2800300038004a110804100218b8910220820a2800300138004a110805100218",
            "b8910220820a2800300238004a110806100118e8ec0820f40e2800300038004a110807100118e8ec0820f50e28003000",
            "38004a110808100118e8ec0820f60e2800300038004a110809100118e8ec0820810a2800300038004a12080a100018d8",
            "9e0820919f022800300038004a12080b100018f8c90420e9f5012800300038004a12080c10001880f10420f1ff012800",
            "300038004a12080d10001880f10420f4ff012800300038004a12080e10001880f104208c9f022800300038004a12080f",
            "100018d08603208d9f022800300038004a110810100018987520f0ff012800300038004a110811100018987520f3ff01",
            "2800300038004a110812100018b81720f2ff012800300038004a110813100018b81720efff012800300038004a120814",
            "100018fca402209681022800300038004a120815100018fca40220af81022800300038004a140816100318b89102209b",
            "8002289c8002300038004a0e08171004186420002800300038005208089ea20110321802",
        ),
    ),
    (
        89,
        11,
        concat!(
            "080410a5a2011832200028023210080010001800200128003000380040003aa9010801100018002000280030d0beefd7",
            "063a210a166f746572796e3a63726561747572652e626164676572106118fa01200328003a2a0a1f6f746572796e3a63",
            "726561747572652e636f727275707465645f67686f7374103d188d0b200328003a1e0a136f746572796e3a6372656174",
            "7572652e626174103a18f403200328004a06080112001a004a06080012001a004a06080012001a004a06080012001a00",
            "4a06080012001a00580142060800100018054206080010001805420608001000180542060800100018054a1108001002",
            "18a08d0620f30e2800300038004a110801100218b8910220f30e2800300138004a110802100218b8910220f30e280030",
            "0238004a110803100218a08d0620820a2800300038004a110804100218b8910220820a2800300138004a110805100218",
            "b8910220820a2800300238004a110806100118e8ec0820f40e2800300038004a110807100118e8ec0820f50e28003000",
            "38004a110808100118e8ec0820f60e2800300038004a110809100118e8ec0820810a2800300038004a12080a100018d8",
            "9e0820919f022800300038004a12080b100018f8c90420e9f5012800300038004a12080c10001880f10420f1ff012800",
            "300038004a12080d10001880f10420f4ff012800300038004a12080e10001880f104208c9f022800300038004a12080f",
            "100018d08603208d9f022800300038004a110810100018987520f0ff012800300038004a110811100018987520f3ff01",
            "2800300038004a110812100018b81720f2ff012800300038004a110813100018b81720efff012800300038004a120814",
            "100018fca402209681022800300038004a120815100018fca40220af81022800300038004a140816100318b89102209b",
            "8002289c8002300038004a0e08171004186420002800300038005208089ea20110321802",
        ),
    ),
];
