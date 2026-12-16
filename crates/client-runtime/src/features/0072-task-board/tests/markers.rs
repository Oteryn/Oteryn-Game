use super::*;
use oteryn_session::{Admission, CharacterId, read_frame, write_frame};
use std::time::Duration;
use task_board::full::{self, CAPABILITY_TASK_BOARD_MARKERS_V1};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[test]
fn qualification_send_full_accepts_negotiated_bestiary_markers() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    exchange(false).await?;
                    exchange(true).await
                })
        })?
        .join()
        .map_err(|_| "Task Board session test thread panicked")?
}

async fn exchange(selected: bool) -> Result<(), Error> {
    let reply = full::Reply {
        refusal: 0,
        period: 1,
        points: 0,
        bounty_points: 0,
        soulseals: 0,
        weekly: full::Weekly {
            started: false,
            difficulty: 0,
            expanded: false,
            multiplier: 1,
            kill_experience: 0,
            delivery_experience: 0,
            pending_points: 0,
            pending_soulseals: 0,
            kills: vec![],
            deliveries: vec![],
        },
        weekly_results: None,
        bounty: full::Bounty {
            elite: false,
            state: 1,
            difficulty: 0,
            selected: 0,
            current: 0,
            rerolls: 0,
            daily_reroll_at: 0,
            daily_bounty_claimed_for_committed_reset: false,
            offers: vec![full::BountyOffer {
                elite: false,
                dust: 0,
                race: "oteryn:creature.rat".into(),
                required: 25,
                experience: 100,
                points: 3,
                grade: 1,
            }],
            active: None,
            lists: vec![],
        },
        talisman: Default::default(),
        shop: vec![],
    };
    let payload = full::encode_reply_with_markers(
        &reply,
        full::Markers {
            bounty_bestiary: 1,
            ..Default::default()
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let (client, mut server) = tokio::io::duplex(4096);
    let peer = tokio::spawn(async move {
        read_frame(&mut server).await?;
        let mut accepted = Vec::new();
        for field in 1..=3 {
            bytes(&mut accepted, field, &identity(field));
        }
        accepted.extend_from_slice(&[32, 1, 48, 7, 56, 1, 64, 1, 72, 1, 80]);
        varint(&mut accepted, task_board::CAPABILITY_TASK_BOARD_V1 as usize);
        if selected {
            accepted.push(80);
            varint(&mut accepted, CAPABILITY_TASK_BOARD_MARKERS_V1 as usize);
        }
        write_frame(&mut server, &frame(2, 0, 0, &accepted)).await?;

        let mut spatial = Vec::new();
        bytes(&mut spatial, 1, &[0x11; 32]);
        bytes(&mut spatial, 2, &[]);
        let mut body = Vec::new();
        for (domain, projection) in [(1, spatial.as_slice()), (2, &[][..])] {
            let mut entry = vec![8, domain, 16, 1, 24, 1];
            bytes(&mut entry, 4, projection);
            bytes(&mut body, 1, &entry);
        }
        let mut begin = vec![8, 1, 16, 1, 24];
        varint(&mut begin, body.len());
        begin.extend_from_slice(&[32, 40]);
        let mut chunk = vec![8, 1];
        bytes(&mut chunk, 3, &body);
        for (kind, payload) in [(11, begin.as_slice()), (12, &chunk), (13, &[8, 1])] {
            write_frame(&mut server, &frame(kind, 1, 0, payload)).await?;
        }
        let request =
            full::encode_request(&full::Request::query()).map_err(|error| format!("{error:?}"))?;
        let mut command = vec![8, 7, 16];
        varint(&mut command, task_board::COMMAND_TYPE_TASK_BOARD as usize);
        bytes(&mut command, 4, &request);
        // Field 16 (two-byte tag) is the admitted GameSession id from accepted field 1.
        command.extend_from_slice(&[130, 1, 16]);
        command.extend_from_slice(&identity(1));
        assert_eq!(read_frame(&mut server).await?, frame(7, 1, 0, &command));
        let mut result = vec![8, 7, 16, CommandStatus::Accepted as u8];
        bytes(&mut result, 5, &payload);
        write_frame(&mut server, &frame(8, 1, 41, &result)).await?;
        Ok::<_, Error>(())
    });
    let response = async {
        let mut session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&identity(4))?,
                admission_material: b"grant",
                client_build_id: "qualification-task-board-test",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        assert_eq!(
            session.is_selected(CAPABILITY_TASK_BOARD_MARKERS_V1),
            selected
        );
        send_full(&mut session, &full::Request::query()).await
    }
    .await;
    peer.await??;
    if selected {
        assert_eq!(response?, reply);
    } else {
        assert!(matches!(response, Err(SessionError::SessionUnusable)));
    }
    Ok(())
}

fn identity(marker: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}

fn frame(kind: u8, generation: u8, sequence: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![8, kind];
    if generation != 0 {
        frame.extend_from_slice(&[16, generation]);
    }
    if sequence != 0 {
        frame.extend_from_slice(&[24, sequence]);
    }
    bytes(&mut frame, 4, payload);
    frame
}

fn bytes(output: &mut Vec<u8>, field: u8, value: &[u8]) {
    output.push((field << 3) | 2);
    varint(output, value.len());
    output.extend_from_slice(value);
}

fn varint(output: &mut Vec<u8>, mut value: usize) {
    while value >= 128 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}
