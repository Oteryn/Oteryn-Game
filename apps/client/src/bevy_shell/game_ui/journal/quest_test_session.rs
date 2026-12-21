use oteryn_client_runtime::quest_log::{
    CAPABILITY_QUEST_LOG_V1, CAPABILITY_QUEST_MISSION_TRACKING_V1, QuestLog, TrackedMission,
    decode_quest_mission_track, encode_quest_log_missions, encode_quest_mission_track,
};
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId, decode_wire_envelope,
    encode_command_result, encode_server_accepted, encode_single_chunk_snapshot, world_object,
    world_spatial::{self, ActorPosition, WorldSpatialObservation},
};
use oteryn_session::{Admission, CharacterId, CommandStatus, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error>;
pub(crate) const DEADLINE: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

pub(crate) async fn admit(
    client: DuplexStream,
    server: &mut DuplexStream,
    caps: &[u32],
    payload: &[u8],
) -> Result<Session<DuplexStream>, Error> {
    let peer = async {
        let _ = read_frame(server).await?;
        write_frame(
            server,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id: GameSessionId::decode(&id(2))?,
                world_id: WorldId::decode(&id(3))?,
                channel_id: ChannelId::decode(&id(4))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: caps,
            })?,
        )
        .await?;
        let spatial = world_spatial::encode_world_spatial(&WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
        let overlay = world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|_| "overlay encode")?;
        for frame in encode_single_chunk_snapshot(
            1,
            1,
            0,
            &[
                DomainSnapshot {
                    domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    revision: 0,
                    snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                    payload: &spatial,
                },
                DomainSnapshot {
                    domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    revision: 0,
                    snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    payload: &overlay,
                },
                DomainSnapshot {
                    domain_id: 16,
                    revision: 0,
                    snapshot_type: 1,
                    payload,
                },
            ],
        )? {
            write_frame(server, &frame).await?;
        }
        Ok::<_, Error>(())
    };
    let (admitted, sent) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(1))?,
                admission_material: b"quest-tracker",
                client_build_id: "quest-tracker-test",
                supported_capabilities: caps,
                deadline: DEADLINE,
            },
        ),
        peer,
    );
    sent?;
    Ok(admitted?)
}

#[test]
fn runtime_quest_exchange_accepts_cap_refusal_with_577() -> Result<(), Error> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        tokio::time::timeout(DEADLINE, async {
            let (client, mut server) = tokio::io::duplex(4096);
            let caps = [
                CAPABILITY_QUEST_LOG_V1,
                CAPABILITY_QUEST_MISSION_TRACKING_V1,
            ];
            let log = QuestLog::default();
            let snapshot = encode_quest_log_missions(&log).map_err(|_| "snapshot encode")?;
            let mut session = admit(client, &mut server, &caps, &snapshot).await?;
            let pairs: Vec<_> = (1..=6)
                .map(|quest_index| TrackedMission {
                    quest_index,
                    mission_index: 1,
                })
                .collect();
            let payload =
                encode_quest_mission_track(&pairs).map_err(|_| "tracking request encode")?;
            let peer = async {
                let frame = read_frame(&mut server).await?;
                let command = decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(command.command_type, 6318);
                assert_eq!(decode_quest_mission_track(command.payload), Ok(pairs));
                write_frame(
                    &mut server,
                    &encode_command_result(
                        1,
                        1,
                        command.command_id,
                        CommandStatus::Rejected,
                        &[8, 5],
                    )?,
                )
                .await?;
                Ok::<_, Error>(())
            };
            let (result, sent) = tokio::join!(
                oteryn_client_runtime::quest_log::send(&mut session, &payload),
                peer,
            );
            sent?;
            let result = result?;
            assert_eq!(result.status, CommandStatus::Rejected);
            assert_eq!(result.payload, [8, 5]);
            Ok::<_, Error>(())
        })
        .await
    })???;
    Ok(())
}
