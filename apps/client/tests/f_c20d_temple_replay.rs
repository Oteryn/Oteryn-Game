//! Replay server-emitted lethal and successor snapshot payloads through native play.
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::actor_spell::{
    DELTA_TYPE_ACTOR_VITALS_V1, SNAPSHOT_TYPE_ACTOR_VITALS_V1, STATE_DOMAIN_ACTOR_VITALS,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, DELTA_TYPE_WORLD_SPATIAL_V1,
    SNAPSHOT_TYPE_WORLD_SPATIAL_V1, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection,
    decode_step_intent, decode_world_spatial, encode_world_spatial,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

// Copied byte-for-byte from C20D_SOCKET_CAPTURE in f_c20d_socket.rs.
// These are the lethal StateDelta payload and the successor's two SnapshotChunk domains.
const LETHAL: &[u8] = &[0x10, 0xb9, 0x01, 0x18, 0x5a, 0x20, 0x5a, 0x28, 0x64];
const TEMPLE_SPATIAL: &[u8] = &[
    0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3, 0xd4, 0x3a,
    0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93, 0x8d, 0xcf,
    0x32, 0xbf, 0x12, 0x04, 0x08, 0x14, 0x18, 0x0e,
];
const REFILL: &[u8] = &[
    0x08, 0x96, 0x01, 0x10, 0x96, 0x01, 0x18, 0x37, 0x20, 0x37, 0x28, 0x64, 0x38, 0x01,
];

#[test]
fn captured_temple_refill_resets_native_input_before_the_next_step() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime
                .block_on(async { tokio::time::timeout(Duration::from_secs(10), replay()).await? })
        })?
        .join()
        .map_err(|_| "temple replay thread panicked")?
}

fn id(marker: u8) -> [u8; 16] {
    let mut value = [marker; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

async fn send_join(peer: &mut DuplexStream) -> Result<(), Error> {
    assert_eq!(
        wire::decode_wire_envelope(&read_frame(peer).await?)?.message_type(),
        wire::MessageType::ClientBootstrap
    );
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
            selected_capabilities: &[],
        })?,
    )
    .await?;
    let mut before = decode_world_spatial(TEMPLE_SPATIAL).map_err(|error| format!("{error:?}"))?;
    before.actor_position.x = 9;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                payload: &encode_world_spatial(&before),
            },
            wire::DomainSnapshot {
                domain_id: wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_ACTOR_VITALS,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                payload: REFILL,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn replay() -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"temple-replay",
                client_build_id: "native-temple-replay",
                supported_capabilities: &[],
                deadline: Duration::from_secs(3),
            }
        ),
        send_join(&mut peer)
    );
    joined?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    view.arrow(StepDir::North);
    for (sequence, domain, base, kind, payload) in [
        (
            2,
            STATE_DOMAIN_ACTOR_VITALS,
            1,
            DELTA_TYPE_ACTOR_VITALS_V1,
            LETHAL,
        ),
        (
            3,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            1,
            DELTA_TYPE_WORLD_SPATIAL_V1,
            TEMPLE_SPATIAL,
        ),
        (
            4,
            STATE_DOMAIN_ACTOR_VITALS,
            2,
            DELTA_TYPE_ACTOR_VITALS_V1,
            REFILL,
        ),
    ] {
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, sequence, domain, base, base + 1, kind, payload)?,
        )
        .await?;
        if sequence == 2 {
            while !link.actor_vitals().is_some_and(|vitals| vitals.health == 0) {
                tokio::task::yield_now().await;
            }
            assert_eq!(view.tick(&link), Ok(()));
            assert!(view.gameplay_input_blocked(&link));
            assert_eq!(view.map_center(), (9, 0, 7));
            link.request(StepDir::East);
        }
    }

    while !link.actor_vitals().is_some_and(|vitals| vitals.health > 0) {
        tokio::task::yield_now().await;
    }
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(view.map_center(), (10, 0, 7));
    let vitals = link.actor_vitals().ok_or("native refill projection")?;
    assert_eq!(
        (
            vitals.health,
            vitals.max_health,
            vitals.mana,
            vitals.max_mana
        ),
        (150, 150, 55, 55)
    );
    assert!(view.acknowledge_death(&link));
    while view.gameplay_input_blocked(&link) {
        tokio::task::yield_now().await;
    }
    assert_eq!(view.tick(&link), Ok(()));
    view.arrow(StepDir::West);
    assert_eq!(view.tick(&link), Ok(()));
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_id, 1);
    assert_eq!(command.command_type, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT);
    assert_eq!(
        decode_step_intent(command.payload).map_err(|error| format!("{error:?}"))?,
        StepDirection::West,
    );
    drop(peer);
    drop(link);
    task.await?;
    Ok(())
}
