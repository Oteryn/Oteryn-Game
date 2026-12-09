use std::time::Duration;

use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::cyclopedia_tracker::{Intent, tracker_rows};
use oteryn_protocol_oteryn::{self as wire, cyclopedia_tracker as tracker};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1];

#[test]
fn both_tracker_deltas_survive_delayed_details_and_rejoin() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, scenario()).await? })
        })?
        .join()
        .map_err(|_| "tracker scenario panicked")?
}

async fn scenario() -> TestResult {
    let initial = [tracker_payload(false, 9)?, tracker_payload(true, 2)?];
    let updated = [tracker_payload(false, 10)?, tracker_payload(true, 3)?];
    let join = join_frames(1, 1, &initial)?;
    let (session, mut peer) = admit(&join).await?;
    // Replay the first join to retain the last acknowledged continuity. The replacement
    // transport must converge even when recovery starts from before the live refreshes.
    let (acknowledged, _) = admit(&join).await?;
    let recovery = acknowledged.disconnect();

    let (link, commands, outbox) = play_channel();
    let serving = async {
        await_counts(&link, [9, 2]).await;
        for (slot, (before, after)) in initial.iter().zip(&updated).enumerate() {
            let boss = slot == 1;
            link.cyclopedia_tracker_change(boss, Intent::Read, "");
            let frame = read_frame(&mut peer).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            let request = envelope.client_command(1)?;
            assert_eq!(
                request.command_type,
                if boss {
                    tracker::COMMAND_TYPE_BOSSTIARY_TRACKER
                } else {
                    tracker::COMMAND_TYPE_BESTIARY_TRACKER
                }
            );
            assert!(request.payload.is_empty());

            let revision = u64::try_from(slot)? + 1;
            let sequence = 2 * revision;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    sequence,
                    tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER,
                    revision,
                    revision + 1,
                    tracker::DELTA_TYPE_CYCLOPEDIA_TRACKER_V1,
                    after,
                )?,
            )
            .await?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence + 1,
                    request.command_id,
                    wire::CommandStatus::Accepted,
                    before,
                )?,
            )
            .await?;
            while link.cyclopedia_tracker_panel().pending {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                counts(&link),
                if boss {
                    [Some(10), Some(3)]
                } else {
                    [Some(10), Some(2)]
                }
            );
        }
        drop(peer);
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let ((), result) = tokio::join!(run_session(session, commands, outbox), serving);
    result?;

    let (transport, mut peer) = tokio::io::duplex(4096);
    let resume_peer = async {
        let frame = read_frame(&mut peer).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_resume()?;
        assert_eq!(
            request.game_session_id,
            wire::GameSessionId::decode(&id(1))?
        );
        assert_eq!(request.last_applied_server_sequence, 1);
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: request.game_session_id,
                connection_generation: 2,
                current_server_sequence: 5,
                next_command_id: 3,
                schema_revision: 1,
                selected_capabilities: CAPABILITIES,
            })?,
        )
        .await?;
        send_join(&mut peer, &join_frames(2, 5, &updated)?).await
    };
    let (resumed, reply) = tokio::join!(
        Session::resume(
            transport,
            recovery,
            Recovery {
                reconnect_material: b"tracker-reconnect",
                schema_revision: 1,
                client_build_id: "tracker-wire-test",
                deadline: DEADLINE,
                appearance_items: None,
            }
        ),
        resume_peer,
    );
    reply?;
    let (link, commands, outbox) = play_channel();
    let observe = async {
        await_counts(&link, [10, 3]).await;
        drop(peer);
    };
    tokio::join!(run_session(resumed?, commands, outbox), observe);
    Ok(())
}

fn counts(link: &PlayLink) -> [Option<u32>; 2] {
    let panel = link.cyclopedia_tracker_panel();
    [false, true].map(|boss| tracker_rows(&panel, boss).first().map(|row| row.kill_count))
}

async fn await_counts(link: &PlayLink, expected: [u32; 2]) {
    while counts(link) != expected.map(Some) {
        tokio::task::yield_now().await;
    }
}

fn id(mark: u8) -> [u8; 16] {
    let mut id = [mark; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn tracker_payload(boss: bool, kill_count: u32) -> TestResult<Vec<u8>> {
    let (creature_key, thresholds) = if boss {
        ("oteryn:creature.ferumbras", [1, 3, 5])
    } else {
        ("oteryn:creature.rat", [10, 100, 250])
    };
    tracker::encode_snapshot(&tracker::TrackerSnapshot {
        boss,
        entries: vec![tracker::TrackerEntry {
            creature_key: creature_key.into(),
            kill_count,
            thresholds,
            completed: false,
        }],
    })
    .ok_or_else(|| "invalid tracker payload".into())
}

fn join_frames(
    generation: u64,
    sequence: u64,
    payloads: &[Vec<u8>; 2],
) -> TestResult<[Vec<u8>; 3]> {
    let bestiary = tracker::decode_snapshot(&payloads[0]).ok_or("Bestiary payload")?;
    let bosstiary = tracker::decode_snapshot(&payloads[1]).ok_or("Bosstiary payload")?;
    let domain = tracker::encode_domain_snapshot(&bestiary, &bosstiary).ok_or("tracker domain")?;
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
    Ok(wire::encode_single_chunk_snapshot(
        generation,
        generation,
        sequence,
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
            wire::DomainSnapshot {
                domain_id: tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER,
                revision: 1,
                snapshot_type: tracker::SNAPSHOT_TYPE_CYCLOPEDIA_TRACKER_V1,
                payload: &domain,
            },
        ],
    )?)
}

async fn send_join(peer: &mut DuplexStream, frames: &[Vec<u8>]) -> TestResult {
    for frame in frames {
        write_frame(peer, frame).await?;
    }
    Ok(())
}

async fn admit(frames: &[Vec<u8>]) -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (transport, mut peer) = tokio::io::duplex(4096);
    let serve = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(1))?,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPABILITIES,
            })?,
        )
        .await?;
        send_join(&mut peer, frames).await
    };
    let (session, served) = tokio::join!(
        Session::admit(
            transport,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"tracker-admission",
                client_build_id: "tracker-wire-test",
                supported_capabilities: CAPABILITIES,
                deadline: DEADLINE,
            }
        ),
        serve,
    );
    served?;
    Ok((session?, peer))
}
