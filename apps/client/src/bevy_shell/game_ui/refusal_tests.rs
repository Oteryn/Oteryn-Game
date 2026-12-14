use crate::combat_input::PlayCommand;
use crate::play::{Outbox, run_session};
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, CharacterId, CommandStatus, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::{io::DuplexStream, sync::mpsc::UnboundedReceiver, task::JoinHandle};

pub(super) type Error = Box<dyn std::error::Error + Send + Sync>;
pub(super) type Exchange = (u32, Vec<u8>, CommandStatus, Vec<u8>);
pub(super) type Domain<'a> = (u32, u32, &'a [u8]);

pub(super) fn run(test: impl FnOnce() -> Result<(), Error> + Send + 'static) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(test)?
        .join()
        .map_err(|_| "native refusal test thread failed")?
}

pub(super) async fn wait_for(ready: impl Fn() -> bool) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !ready() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

pub(super) const PLAYER: wire::world_spatial_entities::EntityRef =
    wire::world_spatial_entities::EntityRef {
        identity: [8; 16],
        generation: 1,
    };

pub(super) fn player_spatial(item_handles: bool) -> Result<Vec<u8>, Error> {
    use wire::world_spatial_entities as spatial;
    let position = oteryn_session::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let snapshot = spatial::WorldSpatialEntitiesSnapshot {
        content_generation: [17; 32],
        actor_position: position,
        own_identity: PLAYER.identity,
        entities: vec![spatial::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: spatial::EntityKind::Player,
            entity: PLAYER,
            position,
            detail: spatial::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
    };
    let result = if item_handles {
        spatial::encode_world_spatial_entities_snapshot_with_item_handles(&snapshot)
    } else {
        spatial::encode_world_spatial_entities_snapshot(&snapshot)
    };
    result.map_err(|error| format!("{error:?}").into())
}

pub(super) async fn play(
    commands: UnboundedReceiver<PlayCommand>,
    outbox: Outbox,
    capabilities: &[u32],
    spatial: Option<(u32, &[u8])>,
    extra: &[Domain<'_>],
    exchanges: Vec<Exchange>,
) -> Result<JoinHandle<Result<DuplexStream, Error>>, Error> {
    const ID: [u8; 16] = [
        1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1,
    ];
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&ID)?,
        world_id: wire::WorldId::decode(&ID)?,
        channel_id: wire::ChannelId::decode(&ID)?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: capabilities,
    })?;
    let mut core = vec![10, 32];
    core.extend([17; 32]);
    core.extend([18, 6, 8, 0, 16, 0, 24, 0]);
    let (kind, spatial) = spatial.unwrap_or((1, &core));
    let mut domains = vec![(1, kind, spatial), (2, 1, &[][..])];
    domains.extend_from_slice(extra);
    let domains: Vec<_> = domains
        .into_iter()
        .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
            domain_id,
            revision: 1,
            snapshot_type,
            payload,
        })
        .collect();
    let join = wire::encode_single_chunk_snapshot(1, 1, 1, &domains)?;
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(async move {
        let bootstrap = read_frame(&mut server).await?;
        wire::decode_wire_envelope(&bootstrap)?.client_bootstrap()?;
        write_frame(&mut server, &accepted).await?;
        for frame in join {
            write_frame(&mut server, &frame).await?;
        }
        for (id, (kind, request, status, payload)) in (1..).zip(exchanges) {
            let frame =
                tokio::time::timeout(Duration::from_secs(5), read_frame(&mut server)).await??;
            let envelope = wire::decode_wire_envelope(&frame)?;
            let command = envelope.client_command(1)?;
            assert_eq!(command.command_id, id);
            assert_eq!(command.command_type, kind);
            assert_eq!(command.payload, request);
            let result = wire::encode_command_result(1, id + 1, id, status, &payload)?;
            write_frame(&mut server, &result).await?;
        }
        // Keep the transport open until the test observes the reply.
        Ok(server)
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&ID)?,
            admission_material: b"native-refusal-test",
            client_build_id: "native-refusal-test",
            supported_capabilities: capabilities,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    tokio::spawn(run_session(session, commands, outbox));
    Ok(peer)
}
