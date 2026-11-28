use oteryn_session::test_support::wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
pub(crate) const DEADLINE: Duration = Duration::from_secs(5);

pub(crate) async fn admit(
    capabilities: &[u32],
    extra: &[wire::DomainSnapshot<'_>],
) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let id = |marker| {
        let mut id = [marker; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: position,
        });
    let mut domains = vec![wire::DomainSnapshot {
        domain_id: 2,
        revision: 1,
        snapshot_type: 1,
        payload: &[],
    }];
    if !extra.iter().any(|domain| domain.domain_id == 1) {
        domains.push(wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        });
    }
    domains.extend_from_slice(extra);
    domains.sort_by_key(|domain| domain.domain_id);

    let (session, sent) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"grant",
                client_build_id: "native-refusal-test",
                supported_capabilities: capabilities,
                deadline: DEADLINE,
            },
        ),
        async {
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
                    selected_capabilities: capabilities,
                })?,
            )
            .await?;
            for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
                write_frame(&mut peer, &frame).await?;
            }
            Ok::<(), Error>(())
        }
    );
    sent?;
    Ok((session?, peer))
}
