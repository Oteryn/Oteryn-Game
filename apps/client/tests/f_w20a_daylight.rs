use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPS: &[u32] = &[6, 19];
const DEADLINE: Duration = Duration::from_secs(5);
const SESSION: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1];
// Domain 18 from the dusk/dawn wire vectors in dispatch's f_w20a_daylight.
// Keep the recorded light payloads independent of the clock encoder.
const JOIN_DAY: &[u8] = &[8, 150, 8, 16, 250, 1, 24, 215, 1];
const DUSK_DELTA: &[u8] = &[
    8, 9, 16, 1, 24, 1, 34, 17, 8, 18, 24, 1, 32, 1, 42, 9, 8, 154, 8, 16, 243, 1, 24, 215, 1,
];
const RESUME_DAWN: &[u8] = &[8, 232, 2, 16, 47, 24, 215, 1];

#[test]
fn w20a_wire_join_dusk_and_resume_each_update_clock_and_ambient_once() -> TestResult {
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join();
    match result {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

async fn replay() -> TestResult {
    let (session, mut peer) = admit().await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let play = tokio::spawn(run_session(session, commands, outbox));
    assert_render(&mut view, &link, "17:26", 250).await?;
    write_frame(&mut peer, DUSK_DELTA).await?;
    assert_render(&mut view, &link, "17:30", 243).await?;
    play.abort();
    assert!(play.await.is_err_and(|error| error.is_cancelled()));

    // Replay the same join prefix to obtain a real RecoveryState at the cursor
    // of a peer that lost the dusk frame before applying it.
    let (before_dusk, _) = admit().await?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let response = async {
        let frame = read_frame(&mut peer).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_resume()?;
        assert_eq!(request.last_applied_server_sequence, 0);
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&SESSION)?,
                connection_generation: 2,
                current_server_sequence: 1,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        send_snapshot(&mut peer, 2, 1, RESUME_DAWN).await
    };
    let (resumed, response) = tokio::join!(
        Session::resume(
            client,
            before_dusk.disconnect(),
            Recovery {
                reconnect_material: b"w20a-recovery",
                schema_revision: 1,
                client_build_id: "w20a-fixture",
                deadline: DEADLINE,
                appearance_items: None,
            },
        ),
        response,
    );
    response?;
    let resumed = resumed?;
    assert_eq!(resumed.last_server_sequence(), 1);
    let (link, commands, outbox) = play_channel();
    let play = tokio::spawn(run_session(resumed, commands, outbox));
    assert_render(&mut view, &link, "06:00", 47).await?;
    play.abort();
    assert!(play.await.is_err_and(|error| error.is_cancelled()));
    Ok(())
}

async fn assert_render(
    view: &mut PlayView,
    link: &PlayLink,
    time: &str,
    ambient: u8,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            view.tick(link).map_err(|error| format!("{error:?}"))?;
            if view.world_clock_text().as_deref() == Some(time) {
                break;
            }
            tokio::task::yield_now().await;
        }
        Ok::<(), String>(())
    })
    .await??;
    assert_eq!(view.scene().sprites().lighting.ambient, [ambient; 3]);
    assert!(link.poll().is_none(), "the delivery must drain in one tick");
    view.tick(link).map_err(|error| format!("{error:?}"))?;
    assert_eq!(view.world_clock_text().as_deref(), Some(time));
    assert_eq!(view.scene().sprites().lighting.ambient, [ambient; 3]);
    Ok(())
}

async fn admit() -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let response = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&SESSION)?,
                world_id: wire::WorldId::decode(&SESSION)?,
                channel_id: wire::ChannelId::decode(&SESSION)?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        send_snapshot(&mut peer, 1, 0, JOIN_DAY).await
    };
    let (session, response) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&SESSION)?,
                admission_material: b"w20a-admission",
                client_build_id: "w20a-fixture",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            },
        ),
        response,
    );
    response?;
    Ok((session?, peer))
}

async fn send_snapshot(
    peer: &mut DuplexStream,
    generation: u64,
    revision: u64,
    clock: &[u8],
) -> TestResult {
    use wire::world_spatial_entities::{
        EntityDetail, EntityFields, EntityKind, EntityLights, EntityRef,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_fields,
    };
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: SESSION,
            entities: vec![WorldSpatialEntity {
                entity: EntityRef {
                    identity: SESSION,
                    generation: 1,
                },
                kind: EntityKind::Player,
                position,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            }],
        },
        EntityFields::selected(CAPS),
        &EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        generation,
        1,
        revision,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: 18,
                revision,
                snapshot_type: 1,
                payload: clock,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
