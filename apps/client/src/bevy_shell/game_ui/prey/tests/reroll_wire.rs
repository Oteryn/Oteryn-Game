use oteryn_session::{Admission, Session, prey, read_frame, test_support::wire, write_frame};
use std::time::Duration;
use tokio::{io::DuplexStream, task::JoinHandle};
use wire::{world_object, world_spatial};

pub(super) type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[prey::CAPABILITY_PREY_V1];

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

pub(super) async fn admit(
    deadline: u64,
    next_deadline: u64,
) -> Result<(Session<DuplexStream>, JoinHandle<Result<(), Error>>), Error> {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(serve(server, deadline, next_deadline));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"prey-reroll-test",
            client_build_id: "prey-reroll-test",
            supported_capabilities: CAPS,
            deadline: Duration::from_secs(3),
        },
    )
    .await?;
    Ok((session, peer))
}

async fn serve(mut server: DuplexStream, deadline: u64, next_deadline: u64) -> Result<(), Error> {
    read_frame(&mut server).await?;
    write_frame(
        &mut server,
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
    let spatial = world_spatial::encode_world_spatial(&world_spatial::WorldSpatialObservation {
        content_generation: [17; 32],
        actor_position: world_spatial::ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
    });
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(&mut server, &frame).await?;
    }

    let initial = super::prey_reply(5, deadline);
    let mut rerolled = initial.clone();
    rerolled.slots[1].free_reroll_at = next_deadline;
    for (sequence, request, reply) in [
        (1, prey::Request::Query, &initial),
        (2, prey::Request::ListReroll { slot: 2 }, &rerolled),
        (3, prey::Request::Query, &rerolled),
    ] {
        let frame = read_frame(&mut server).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let command = envelope.client_command(1)?;
        assert_eq!(command.command_id, sequence);
        assert_eq!(command.command_type, prey::COMMAND_TYPE_PREY);
        assert_eq!(prey::decode_request(command.payload), Ok(request));
        let payload = prey::encode_reply(reply).map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut server,
            &wire::encode_command_result(
                1,
                sequence,
                command.command_id,
                wire::CommandStatus::Accepted,
                &payload,
            )?,
        )
        .await?;
    }
    let mut byte = [0];
    assert_eq!(
        tokio::io::AsyncReadExt::read(&mut server, &mut byte).await?,
        0
    );
    Ok(())
}
