use oteryn_client::{
    combat_input::{CombatCommand, CombatReport},
    input::StepDir,
    play::{PlayEvent, PlayLink, play_channel, run_session},
};
use oteryn_client_ui::condition_status::icon_key;
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::DuplexStream;
use wire::actor_spell::{COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, SpellCastDisposition};
use wire::condition_status::{CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY};
use wire::world_spatial::{
    ActorPosition, CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
    StepDirection, StepDisposition, WorldSpatialObservation, encode_step_intent,
    encode_world_spatial,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPS: &[u32] = &[CAPABILITY_PACED_MOVEMENT_V1, CAPABILITY_CONDITION_STATUS_V1];
const DEADLINE: Duration = Duration::from_secs(10);
// Payloads from the C17a PostgreSQL lost-result case. The replay peer supplies
// admission, vitals, position deltas and the enclosing envelope sequences.
const HASTE: u32 = 105;
const CAST: &[u8] = &[8, 1];
const INTENT: &[u8] = &[8, 105, 16, 1];
const ACTIVE: &[u8] = &[1, 13, 0, 222, 88, 0, 0, 0, 0, 0, 0];
const REFRESH: &[u8] = &[1, 13, 0, 14, 81, 0, 0, 0, 0, 0, 0];
const EXPIRED: &[u8] = &[0];
const FAST_STEP: &[u8] = &[8, 1, 16, 222, 2];
const NORMAL_STEP: &[u8] = &[8, 1, 16, 144, 3];

#[test]
fn haste_wire_replay_keeps_icon_and_step_pace_in_sync_through_expiry() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(DEADLINE, async {
                    let (client, server) = tokio::io::duplex(64 * 1024);
                    let peer = tokio::spawn(replay(server));
                    let session = Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: wire::CharacterId::decode(&id(4))?,
                            admission_material: b"c17a replay",
                            client_build_id: "c17a-haste",
                            supported_capabilities: CAPS,
                            deadline: DEADLINE,
                        },
                    )
                    .await?;
                    let (link, commands, outbox) = play_channel();
                    let task = tokio::spawn(run_session(session, commands, outbox));
                    wait_for(|| link.condition_status_panel().selected).await;
                    link.request_combat(CombatCommand::Cast(
                        NonZeroU32::new(HASTE).ok_or("haste index")?,
                    ));
                    assert_eq!(
                        combat(&link).await?,
                        CombatReport::Cast(SpellCastDisposition::Cast)
                    );

                    condition(&link, Some(22_750)).await?;
                    step(&link, StepDir::East, 350, 3).await?;
                    condition(&link, Some(20_750)).await?;
                    condition(&link, None).await?;
                    step(&link, StepDir::West, 400, 2).await?;
                    drop(link);
                    task.await?;
                    peer.await??;
                    Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                })
                .await?
            })
        })?
        .join()
        .map_err(|_| "C17a client replay thread panicked")?
}

async fn wait_for(mut ready: impl FnMut() -> bool) {
    while !ready() {
        tokio::task::yield_now().await;
    }
}

async fn combat(link: &PlayLink) -> TestResult<CombatReport> {
    loop {
        match link.poll() {
            Some(PlayEvent::Combat(report)) => return Ok(report),
            Some(PlayEvent::Ended(end)) => return Err(format!("session ended: {end:?}").into()),
            _ => tokio::task::yield_now().await,
        }
    }
}

async fn condition(link: &PlayLink, millis: Option<i64>) -> TestResult {
    link.condition_status_request();
    wait_for(|| !link.condition_status_panel().pending).await;
    let actual = link.condition_status_panel();
    assert_eq!(actual.error, None);
    let snapshot = actual.snapshot.ok_or("condition snapshot")?;
    let icons: Vec<_> = snapshot
        .conditions
        .iter()
        .map(|entry| (icon_key(entry.icon), entry.sub_id, entry.remaining_ms))
        .collect();
    let expected: Vec<_> = millis
        .into_iter()
        .map(|value| ("Haste", 0, value))
        .collect();
    assert_eq!(icons, expected);
    Ok(())
}

async fn step(link: &PlayLink, direction: StepDir, wait_ms: u32, x: i32) -> TestResult {
    link.request(direction);
    loop {
        match link.poll() {
            Some(PlayEvent::Stepped(outcome)) => {
                assert_eq!(outcome.disposition, StepDisposition::Moved);
                assert_eq!(outcome.step_wait_ms, wait_ms);
                assert_eq!(
                    outcome
                        .world_spatial_delta
                        .ok_or("applied move")?
                        .value
                        .actor_position,
                    position(x)
                );
                return Ok(());
            }
            Some(PlayEvent::Ended(end)) => return Err(format!("session ended: {end:?}").into()),
            _ => tokio::task::yield_now().await,
        }
    }
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn position(x: i32) -> ActorPosition {
    ActorPosition {
        x,
        y: 11,
        floor: -7,
    }
}

fn spatial(x: i32) -> Vec<u8> {
    encode_world_spatial(&WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: position(x),
    })
}

async fn replay(mut peer: DuplexStream) -> TestResult {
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
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|err| format!("{err:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial(2),
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: 3,
                revision: 1,
                snapshot_type: 1,
                payload: &vitals(200)?,
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }
    let mut sequence = 1;
    let mut spatial_revision = 1;
    let east = encode_step_intent(StepDirection::East);
    let west = encode_step_intent(StepDirection::West);
    let frames = [
        (
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            INTENT,
            CAST,
            None,
        ),
        (COMMAND_TYPE_CONDITION_STATUS_QUERY, &[], ACTIVE, None),
        (
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            east.as_slice(),
            FAST_STEP,
            Some(3),
        ),
        (COMMAND_TYPE_CONDITION_STATUS_QUERY, &[], REFRESH, None),
        (COMMAND_TYPE_CONDITION_STATUS_QUERY, &[], EXPIRED, None),
        (
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            west.as_slice(),
            NORMAL_STEP,
            Some(2),
        ),
    ];
    for (offset, (kind, intent, reply, moved_to)) in frames.into_iter().enumerate() {
        let command_id = u64::try_from(offset)? + 1;
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let command = envelope.client_command(1)?;
        assert_eq!(
            (command.command_id, command.command_type, command.payload),
            (command_id, kind, intent)
        );
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                sequence,
                command_id,
                wire::CommandStatus::Accepted,
                reply,
            )?,
        )
        .await?;
        if kind == COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT {
            sequence += 1;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, 3, 1, 2, 1, &vitals(140)?)?,
            )
            .await?;
        }
        if let Some(x) = moved_to {
            sequence += 1;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    sequence,
                    1,
                    spatial_revision,
                    spatial_revision + 1,
                    1,
                    &spatial(x),
                )?,
            )
            .await?;
            spatial_revision += 1;
        }
    }
    // Keep transport alive until the replay consumer has read the final step.
    use tokio::io::AsyncReadExt;
    assert_eq!(peer.read(&mut [0]).await?, 0);
    Ok(())
}

fn vitals(mana: u32) -> TestResult<Vec<u8>> {
    wire::actor_spell::encode_actor_vitals(&wire::actor_spell::ActorVitals {
        health: 100,
        max_health: 100,
        mana,
        max_mana: 200,
        ..Default::default()
    })
    .map_err(|error| format!("{error:?}").into())
}
