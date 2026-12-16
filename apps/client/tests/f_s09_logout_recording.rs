//! Recorded protocol-oteryn frames through Session, the play task and the logout view.
use oteryn_client::play::{PlayEnd, PlayView, play_channel, run_session};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type TestError = Box<dyn std::error::Error + Send + Sync>;

// Admission copied from the quest-log wire recording, with capability 21 and the
// mandatory core domains only. These frame bodies exclude the length prefix.
const STARTUP: &[&[u8]] = &[
    &[
        8, 2, 34, 66, 10, 16, 1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1, 18,
        16, 1, 147, 79, 16, 124, 0, 112, 2, 128, 91, 59, 17, 34, 51, 68, 2, 26, 16, 1, 147, 79, 16,
        124, 0, 112, 3, 128, 91, 59, 17, 34, 51, 68, 3, 32, 1, 48, 7, 56, 1, 64, 1, 72, 1, 80, 21,
    ],
    &[8, 11, 16, 1, 34, 8, 8, 1, 16, 1, 24, 52, 32, 40],
    &[
        8, 12, 16, 1, 34, 56, 8, 1, 26, 52, 10, 42, 8, 1, 24, 1, 34, 36, 10, 32, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 0, 10, 6,
        8, 2, 24, 1, 34, 0,
    ],
    &[8, 13, 16, 1, 34, 2, 8, 1],
];
// Each logout ends with field 16, the GameSession id from the accepted frame's field 1.
const FIRST_LOGOUT: &[u8] = &[
    8, 7, 16, 1, 34, 25, 8, 7, 16, 23, 34, 0, 130, 1, 16, 1, 147, 79, 16, 124, 0, 112, 1, 128, 91,
    59, 17, 34, 51, 68, 1,
];
const RETRY_LOGOUT: &[u8] = &[
    8, 7, 16, 1, 34, 25, 8, 8, 16, 23, 34, 0, 130, 1, 16, 1, 147, 79, 16, 124, 0, 112, 1, 128, 91,
    59, 17, 34, 51, 68, 1,
];
// Command 7 is rejected with IN_FIGHT for 2,001 ms. Command 8 is accepted.
const FIGHT_REFUSAL: &[u8] = &[
    8, 8, 16, 1, 24, 41, 34, 11, 8, 7, 16, 2, 42, 5, 8, 2, 16, 209, 15,
];
const LOGOUT_ACCEPTED: &[u8] = &[8, 8, 16, 1, 24, 42, 34, 8, 8, 8, 16, 1, 42, 2, 8, 1];

async fn replay(mut server: DuplexStream) -> Result<(), TestError> {
    read_frame(&mut server).await?;
    for frame in STARTUP {
        write_frame(&mut server, frame).await?;
    }
    for (intent, reply) in [
        (FIRST_LOGOUT, FIGHT_REFUSAL),
        (RETRY_LOGOUT, LOGOUT_ACCEPTED),
    ] {
        assert_eq!(read_frame(&mut server).await?, intent);
        write_frame(&mut server, reply).await?;
    }
    assert_eq!(server.read(&mut [0]).await?, 0);
    Ok(())
}

#[test]
fn recorded_fight_refusal_keeps_play_until_logout_is_accepted() -> Result<(), TestError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(replay_in_play)?
        .join()
        .map_err(|_| "logout recording thread panicked")?
}

fn replay_in_play() -> Result<(), TestError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(10), async {
                let (client, server) = tokio::io::duplex(1 << 16);
                let peer = tokio::spawn(replay(server));
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: CharacterId::decode(&[
                            1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22,
                            0x33, 0x44, 4,
                        ])?,
                        admission_material: b"s09-logout-recording",
                        client_build_id: "s09-logout-test",
                        supported_capabilities: &[21],
                        deadline: Duration::from_secs(2),
                    },
                )
                .await?;
                let (link, commands, events) = play_channel();
                let task = tokio::spawn(run_session(session, commands, events));
                let mut view = PlayView::new(TileCoord::new(100, 200), 0, &[])
                    .map_err(|error| format!("{error:?}"))?;
                let initial_status = view.combat_status();
                view.logout(&link);
                loop {
                    assert_eq!(view.tick(&link), Ok(()));
                    let status = view.combat_status();
                    if status != initial_status {
                        assert_eq!(status, "spells 1-4 You may not logout during a fight (3 s)");
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                assert!(!task.is_finished());
                view.logout(&link);
                loop {
                    if let Err(end) = view.tick(&link) {
                        assert_eq!(end, PlayEnd::LoggedOut);
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                task.await?;
                peer.await??;
                Ok::<(), TestError>(())
            })
            .await?
        })
}
