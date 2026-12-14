use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::cyclopedia_tracker::{Intent, tracker_rows};
use oteryn_protocol_oteryn::{
    self as wire,
    cyclopedia_tracker::{self as tracker, TrackerAction, TrackerRequest},
};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1];
const REMOVE: [&str; 2] = ["oteryn:creature.rat", "oteryn:creature.ferumbras"];
const KEEP: [&str; 2] = ["oteryn:creature.troll", "oteryn:creature.orshabaal"];

#[test]
fn f_p22c_reconnect_join_cache_cannot_resurrect_confirmed_tracker_removals() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, scenario()).await? })
        })?
        .join()
        .map_err(|_| "tracker reconnect client panicked")?
}

async fn scenario() -> Result<(), Error> {
    let session_id = wire::GameSessionId::decode(&id(1))?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (initial, ()) = tokio::try_join!(
        async {
            Ok::<_, Error>(
                Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id(4))?,
                        admission_material: b"tracker-admission",
                        client_build_id: "tracker-replay",
                        supported_capabilities: CAPABILITIES,
                        deadline: DEADLINE,
                    },
                )
                .await?,
            )
        },
        async {
            read_frame(&mut peer).await?;
            replay(&mut peer, ADMISSION).await
        },
    )?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (resumed, ()) = tokio::try_join!(
        async {
            Ok::<_, Error>(
                Session::resume(
                    client,
                    initial.disconnect(),
                    Recovery {
                        reconnect_material: b"tracker-resume",
                        schema_revision: 1,
                        client_build_id: "tracker-replay",
                        deadline: DEADLINE,
                        appearance_items: None,
                    },
                )
                .await?,
            )
        },
        async {
            let request = read_frame(&mut peer).await?;
            assert_eq!(
                wire::decode_wire_envelope(&request)?
                    .client_resume()?
                    .game_session_id,
                session_id
            );
            replay(&mut peer, RECONNECT).await
        },
    )?;

    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(resumed, commands, outbox));
    while link.cyclopedia_tracker_panel().bosstiary_snapshot.is_none() {
        tokio::task::yield_now().await;
    }
    for (index, command) in [
        tracker::COMMAND_TYPE_BESTIARY_TRACKER,
        tracker::COMMAND_TYPE_BOSSTIARY_TRACKER,
    ]
    .into_iter()
    .enumerate()
    {
        let boss = index == 1;
        let panel = link.cyclopedia_tracker_panel();
        assert_eq!(tracker_rows(&panel, boss).len(), 2);
        link.cyclopedia_tracker_change(boss, Intent::Remove, REMOVE[index]);
        let request = read_frame(&mut peer).await?;
        let received = wire::decode_wire_envelope(&request)?.client_command(2)?;
        assert_eq!(received.command_type, command);
        assert_eq!(
            tracker::decode_request(received.payload),
            Some(TrackerRequest::Change {
                action: TrackerAction::Remove,
                creature_key: REMOVE[index].into(),
            }),
        );
        assert_eq!(received.command_id, 1 + u64::try_from(index)?);
        write_frame(&mut peer, REMOVED[index]).await?;
        while link.cyclopedia_tracker_panel().pending {
            tokio::task::yield_now().await;
        }
    }
    let panel = link.cyclopedia_tracker_panel();
    for (index, key) in KEEP.into_iter().enumerate() {
        let rows = tracker_rows(&panel, index == 1);
        assert_eq!(
            rows.iter()
                .map(|row| row.creature_key.as_str())
                .collect::<Vec<_>>(),
            [key]
        );
    }
    drop(link);
    drop(peer);
    task.await?;
    Ok(())
}

async fn replay(peer: &mut DuplexStream, frames: &[&[u8]]) -> Result<(), Error> {
    for frame in frames {
        write_frame(peer, frame).await?;
    }
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut value = [marker; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

// Frozen protocol-oteryn frames for admission, same-session resume and the two removal replies.
const ADMISSION: &[&[u8]] = &[
    &[
        8, 2, 34, 67, 10, 16, 1, 1, 1, 1, 1, 1, 112, 1, 128, 1, 1, 1, 1, 1, 1, 1, 18, 16, 2, 2, 2,
        2, 2, 2, 112, 2, 128, 2, 2, 2, 2, 2, 2, 2, 26, 16, 3, 3, 3, 3, 3, 3, 112, 3, 128, 3, 3, 3,
        3, 3, 3, 3, 32, 1, 48, 1, 56, 1, 64, 1, 72, 1, 80, 197, 1,
    ],
    &[8, 11, 16, 1, 34, 9, 8, 1, 16, 1, 24, 242, 1, 32, 1],
    &[
        8, 12, 16, 1, 34, 247, 1, 8, 1, 26, 242, 1, 10, 50, 8, 1, 16, 1, 24, 1, 34, 42, 10, 32, 17,
        17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
        17, 17, 17, 17, 17, 17, 17, 17, 18, 6, 8, 200, 1, 16, 144, 3, 10, 8, 8, 2, 16, 1, 24, 1,
        34, 0, 10, 177, 1, 8, 98, 16, 1, 24, 1, 34, 168, 1, 0, 0, 2, 21, 111, 116, 101, 114, 121,
        110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 116, 114, 111, 108, 108, 0, 0, 0, 1, 0,
        0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20, 0, 19, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101,
        97, 116, 117, 114, 101, 46, 114, 97, 116, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20,
        0, 1, 0, 2, 25, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46,
        111, 114, 115, 104, 97, 98, 97, 97, 108, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20,
        0, 25, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 102,
        101, 114, 117, 109, 98, 114, 97, 115, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20, 0,
    ],
    &[8, 13, 16, 1, 34, 2, 8, 1],
];
const RECONNECT: &[&[u8]] = &[
    &[
        8, 4, 34, 29, 10, 16, 1, 1, 1, 1, 1, 1, 112, 1, 128, 1, 1, 1, 1, 1, 1, 1, 16, 2, 24, 1, 32,
        1, 40, 1, 48, 197, 1,
    ],
    &[8, 11, 16, 2, 34, 9, 8, 2, 16, 1, 24, 242, 1, 32, 1],
    &[
        8, 12, 16, 2, 34, 247, 1, 8, 2, 26, 242, 1, 10, 50, 8, 1, 16, 1, 24, 1, 34, 42, 10, 32, 17,
        17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
        17, 17, 17, 17, 17, 17, 17, 17, 18, 6, 8, 200, 1, 16, 144, 3, 10, 8, 8, 2, 16, 1, 24, 1,
        34, 0, 10, 177, 1, 8, 98, 16, 1, 24, 1, 34, 168, 1, 0, 0, 2, 21, 111, 116, 101, 114, 121,
        110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 116, 114, 111, 108, 108, 0, 0, 0, 1, 0,
        0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20, 0, 19, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101,
        97, 116, 117, 114, 101, 46, 114, 97, 116, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20,
        0, 1, 0, 2, 25, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46,
        111, 114, 115, 104, 97, 98, 97, 97, 108, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20,
        0, 25, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 102,
        101, 114, 117, 109, 98, 114, 97, 115, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20, 0,
    ],
    &[8, 13, 16, 2, 34, 2, 8, 2],
];
const REMOVED: &[&[u8]] = &[
    &[
        8, 8, 16, 2, 24, 2, 34, 48, 8, 1, 16, 1, 42, 42, 0, 0, 1, 21, 111, 116, 101, 114, 121, 110,
        58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 116, 114, 111, 108, 108, 0, 0, 0, 1, 0, 0, 0,
        5, 0, 0, 0, 10, 0, 0, 0, 20, 0,
    ],
    &[
        8, 8, 16, 2, 24, 3, 34, 52, 8, 2, 16, 1, 42, 46, 1, 0, 1, 25, 111, 116, 101, 114, 121, 110,
        58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 111, 114, 115, 104, 97, 98, 97, 97, 108, 0,
        0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 10, 0, 0, 0, 20, 0,
    ],
];
