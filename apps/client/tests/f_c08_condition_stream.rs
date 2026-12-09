//! Replay condition-status replies alongside the actor vitals stream through native Play.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::actor_spell::{
    ActorVitals, DELTA_TYPE_ACTOR_VITALS_V1, SNAPSHOT_TYPE_ACTOR_VITALS_V1,
    STATE_DOMAIN_ACTOR_VITALS, encode_actor_vitals,
};
use wire::condition_status::{
    ActiveCondition, CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY,
    ConditionStatus,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: [u32; 1] = [CAPABILITY_CONDITION_STATUS_V1];

#[test]
fn condition_stream_updates_icons_and_vitals_through_dispel_expiry_and_reentry() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, exercise_stream()).await? })
        })?
        .join()
        .map_err(|_| "C08 Play test thread panicked")?
}

async fn exercise_stream() -> TestResult {
    let (session, mut peer) = admit(1, vitals(150, 55)).await?;
    let (link, commands, outbox) = play_channel();
    let playing = tokio::spawn(run_session(session, commands, outbox));
    while !link.condition_status_panel().selected {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.actor_vitals(), Some(vitals(150, 55)));

    let phases: [(ActorVitals, &[(u8, i64)]); 4] = [
        (vitals(143, 55), &[(1, 5_000), (2, 8_000)]),
        (vitals(141, 55), &[(1, 1_000), (2, 4_000)]),
        (vitals(141, 40), &[(2, 3_000)]),
        (vitals(141, 40), &[]),
    ];
    for (offset, (vitals, rows)) in phases.into_iter().enumerate() {
        let revision = u64::try_from(offset)? + 1;
        let sequence = 2 * revision;
        let payload = encode_actor_vitals(&vitals).map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                sequence,
                STATE_DOMAIN_ACTOR_VITALS,
                revision,
                revision + 1,
                DELTA_TYPE_ACTOR_VITALS_V1,
                &payload,
            )?,
        )
        .await?;
        observe(&link, &mut peer, sequence + 1, vitals, rows).await?;
    }
    drop(link);
    playing.await?;

    // A fresh entry after disconnection publishes the durable vitals in its join
    // snapshot. The first live condition query sees the already-cleansed owner.
    let retained = vitals(141, 40);
    let (session, mut peer) = admit(5, retained).await?;
    assert_eq!(session.actor_vitals(), Some(&retained));
    let (link, commands, outbox) = play_channel();
    let playing = tokio::spawn(run_session(session, commands, outbox));
    while !link.condition_status_panel().selected {
        tokio::task::yield_now().await;
    }
    assert!(link.condition_status_panel().snapshot.is_none());
    observe(&link, &mut peer, 2, retained, &[]).await?;
    drop(link);
    playing.await?;
    Ok(())
}

async fn observe(
    link: &PlayLink,
    peer: &mut DuplexStream,
    sequence: u64,
    vitals: ActorVitals,
    rows: &[(u8, i64)],
) -> TestResult {
    link.condition_status_request();
    let frame = read_frame(&mut *peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(command.command_type, COMMAND_TYPE_CONDITION_STATUS_QUERY);
    assert!(command.payload.is_empty());
    let expected = ConditionStatus {
        conditions: rows
            .iter()
            .map(|&(icon, remaining_ms)| ActiveCondition {
                icon,
                sub_id: 0,
                remaining_ms,
            })
            .collect(),
    };
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            sequence,
            command.command_id,
            wire::CommandStatus::Accepted,
            &expected
                .encode()
                .ok_or("invalid fixture condition status")?,
        )?,
    )
    .await?;
    while link.condition_status_panel().pending {
        tokio::task::yield_now().await;
    }
    let panel = link.condition_status_panel();
    assert_eq!(panel.error, None);
    assert_eq!(panel.snapshot, Some(expected));
    while link.actor_vitals() != Some(vitals) {
        tokio::task::yield_now().await;
    }
    Ok(())
}

fn vitals(health: u32, mana: u32) -> ActorVitals {
    ActorVitals {
        health,
        max_health: 150,
        mana,
        max_mana: 55,
        soul: 100,
        ..ActorVitals::default()
    }
}

fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admit(
    marker: u8,
    vitals: ActorVitals,
) -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let serve = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(marker))?,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: &CAPS,
            })?,
        )
        .await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [0x11; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 200,
                    floor: 0,
                },
            },
        );
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|error| format!("{error:?}"))?;
        let vitals = encode_actor_vitals(&vitals).map_err(|error| format!("{error:?}"))?;
        for frame in wire::encode_single_chunk_snapshot(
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
                wire::DomainSnapshot {
                    domain_id: STATE_DOMAIN_ACTOR_VITALS,
                    revision: 1,
                    snapshot_type: SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                    payload: &vitals,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (served, session) = tokio::join!(
        serve,
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"condition-stream",
                client_build_id: "c08-condition-stream",
                supported_capabilities: &CAPS,
                deadline: DEADLINE,
            },
        ),
    );
    served?;
    Ok((session?, peer))
}
