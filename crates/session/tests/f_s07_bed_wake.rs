use std::{error::Error, num::NonZeroU64, time::Duration};

use oteryn_protocol_oteryn::{
    ChannelId, CharacterId, CommandStatus, DomainSnapshot, GameSessionId, ServerAcceptedValue,
    WorldId,
    actor_spell::{SNAPSHOT_TYPE_ACTOR_VITALS_V1, STATE_DOMAIN_ACTOR_VITALS},
    command_receipt::ReceiptKey,
    decode_wire_envelope, encode_command_result, encode_server_accepted,
    encode_single_chunk_snapshot,
    server_modal::{self, BedReceiptReply},
    world_object::{
        SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1, STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
        encode_world_object_overlay_snapshot,
    },
    world_spatial::{
        ActorPosition, SNAPSHOT_TYPE_WORLD_SPATIAL_V1, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        WorldSpatialObservation, encode_world_spatial,
    },
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;
const CAPABILITIES: &[u32] = &[
    3,
    92,
    server_modal::CAPABILITY_SERVER_MODAL_V1,
    server_modal::CAPABILITY_BED_RECEIPT_V1,
];
const RESTORED_VITALS: &[u8] = &[8, 12, 16, 150, 1, 24, 7, 32, 55, 40, 6];
const SLEEP_RECEIPT: &[u8] = &[1, 0, 0, 0, 0, 0, 0, 4, 210];

#[test]
fn successor_login_installs_wake_vitals_once_across_sleep_receipt_reads() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (client, server) = tokio::io::duplex(4096);
                    let key = ReceiptKey {
                        original_session: GameSessionId::decode(&uuid(1))?,
                        original_command_id: NonZeroU64::new(8)
                            .ok_or("historical sleep command")?,
                    };
                    let peer = tokio::spawn(successor_peer(server, key));
                    let mut session = Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: CharacterId::decode(&uuid(5))?,
                            admission_material: b"fresh-grant",
                            client_build_id: "oteryn-client/test",
                            supported_capabilities: CAPABILITIES,
                            deadline: Duration::from_secs(5),
                        },
                    )
                    .await?;
                    let restored = *session.actor_vitals().ok_or("restored admission vitals")?;
                    assert_eq!((restored.health, restored.mana, restored.soul), (12, 7, 6));
                    assert_eq!((restored.max_health, restored.max_mana), (150, 55));
                    assert_ne!(
                        session.next_command_receipt_key()?.original_session,
                        key.original_session
                    );
                    for _ in 0..2 {
                        assert_eq!(
                            session.bed_sleep_receipt(key).await?,
                            Some(BedReceiptReply::Committed { slept_at_ms: 1234 })
                        );
                        assert_eq!(session.actor_vitals(), Some(&restored));
                    }
                    peer.await??;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "bed wake session test panicked")?
}

async fn successor_peer(mut stream: DuplexStream, key: ReceiptKey) -> TestResult {
    let _ = read_frame(&mut stream).await?;
    write_frame(
        &mut stream,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&uuid(2))?,
            world_id: WorldId::decode(&uuid(3))?,
            channel_id: ChannelId::decode(&uuid(4))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 7,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    let spatial = encode_world_spatial(&WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: ActorPosition {
            x: 0,
            y: 0,
            floor: 0,
        },
    });
    let overlay = encode_world_object_overlay_snapshot(&[]).map_err(|e| format!("{e:?}"))?;
    for frame in encode_single_chunk_snapshot(
        1,
        1,
        40,
        &[
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 5,
                snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 2,
                snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_ACTOR_VITALS,
                revision: 3,
                snapshot_type: SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                payload: RESTORED_VITALS,
            },
            DomainSnapshot {
                domain_id: oteryn_protocol_oteryn::zones_nologout::STATE_DOMAIN_SERVER_MESSAGES,
                revision: 0,
                snapshot_type: 1,
                payload: &[8, 1],
            },
        ],
    )? {
        write_frame(&mut stream, &frame).await?;
    }
    for command_id in [7, 8] {
        let bytes = read_frame(&mut stream).await?;
        let query = decode_wire_envelope(&bytes)?.client_command(1)?;
        assert_eq!(
            query.command_type,
            server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY
        );
        assert_eq!(query.command_id, command_id);
        assert_eq!(
            server_modal::decode_bed_receipt_query(query.payload),
            Some(key)
        );
        write_frame(
            &mut stream,
            &encode_command_result(
                1,
                34 + command_id,
                command_id,
                CommandStatus::Accepted,
                SLEEP_RECEIPT,
            )?,
        )
        .await?;
    }
    Ok(())
}

fn uuid(marker: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}
