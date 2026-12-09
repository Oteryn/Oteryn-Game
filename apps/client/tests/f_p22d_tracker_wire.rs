use std::time::Duration;

use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::cyclopedia_tracker::{Intent, tracker_rows};
use oteryn_protocol_oteryn::{self as wire, cyclopedia_tracker as tracker};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1];

// Domain 98 join payload and live delta envelopes recorded from the P22d PostgreSQL
// boundary scenario at Rat 99 → 100 and Ferumbras 2 → 3. The peer below supplies
// handshake metadata and delays the corresponding read replies until after each delta.
const JOIN: &[u8] = &[
    0, 0, 1, 19, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 114,
    97, 116, 0, 0, 0, 99, 0, 0, 0, 10, 0, 0, 0, 100, 0, 0, 0, 250, 0, 1, 0, 1, 25, 111, 116, 101,
    114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 102, 101, 114, 117, 109, 98, 114,
    97, 115, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 5, 0,
];
const DELTA_1: &[u8] = &[
    8, 9, 16, 1, 24, 2, 34, 56, 8, 98, 16, 1, 24, 2, 32, 1, 42, 46, 1, 0, 1, 25, 111, 116, 101,
    114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 102, 101, 114, 117, 109, 98, 114,
    97, 115, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 5, 0,
];
const DELTA_2: &[u8] = &[
    8, 9, 16, 1, 24, 4, 34, 50, 8, 98, 16, 2, 24, 3, 32, 1, 42, 40, 0, 0, 1, 19, 111, 116, 101,
    114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 114, 97, 116, 0, 0, 0, 100, 0, 0,
    0, 10, 0, 0, 0, 100, 0, 0, 0, 250, 0,
];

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
    let (old_bestiary, old_bosstiary) =
        tracker::decode_domain_snapshot(JOIN).ok_or("recorded tracker join")?;
    let exchanges = [(old_bosstiary, DELTA_1), (old_bestiary, DELTA_2)];
    let join = join_frames(1, 1, JOIN)?;
    let (session, mut peer) = admit(&join).await?;
    // Replay the first join to retain the last acknowledged continuity. The replacement
    // transport must converge even when recovery starts from before the live refreshes.
    let (acknowledged, _) = admit(&join).await?;
    let recovery = acknowledged.disconnect();

    let (link, commands, outbox) = play_channel();
    let serving = async {
        await_counts(&link, [99, 2]).await;
        for (slot, (before, delta)) in exchanges.iter().enumerate() {
            let boss = before.boss;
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

            let sequence = 2 * (u64::try_from(slot)? + 1);
            write_frame(&mut peer, delta).await?;
            let stale = tracker::encode_snapshot(before).ok_or("stale tracker detail")?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence + 1,
                    request.command_id,
                    wire::CommandStatus::Accepted,
                    &stale,
                )?,
            )
            .await?;
            while link.cyclopedia_tracker_panel().pending {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                counts(&link),
                if boss {
                    [Some(99), Some(3)]
                } else {
                    [Some(100), Some(3)]
                }
            );
        }
        drop(peer);
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let ((), result) = tokio::join!(run_session(session, commands, outbox), serving);
    result?;

    let rejoined =
        tracker::encode_domain_snapshot(&recorded_update(DELTA_2)?, &recorded_update(DELTA_1)?)
            .ok_or("paired reconnect snapshot")?;
    let (transport, mut peer) = tokio::io::duplex(4096);
    let resume_peer = async {
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let request = envelope.client_resume()?;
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
        send_join(&mut peer, &join_frames(2, 5, &rejoined)?).await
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
        await_counts(&link, [100, 3]).await;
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

fn recorded_update(frame: &[u8]) -> TestResult<tracker::TrackerSnapshot> {
    let envelope = wire::decode_wire_envelope(frame)?;
    let delta = wire::decode_state_delta(envelope.payload())?;
    assert_eq!(delta.domain_id, tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER);
    tracker::decode_snapshot(delta.payload).ok_or_else(|| "recorded tracker delta payload".into())
}

fn join_frames(generation: u64, sequence: u64, domain: &[u8]) -> TestResult<[Vec<u8>; 3]> {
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
                payload: domain,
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
