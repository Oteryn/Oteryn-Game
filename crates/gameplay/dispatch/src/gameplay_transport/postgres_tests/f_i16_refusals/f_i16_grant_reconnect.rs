use crate::foundation::AuthenticatedTransportRefV1;
use crate::gameplay_transport::connection::{ConnectionEnd, ControlLossResult, ResumeAttempt};

use super::super::house_transfer_fixtures::RecoverySource;
use super::*;

pub(super) async fn grant_survives_reconnect_once(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    grantor: AdmittedSession,
    reader: AdmittedSession,
    grantor_entity: EntityRef,
    reader_entity: EntityRef,
) -> TestResult {
    let permission = |action| Request::Permission {
        action,
        target: Some(reader_entity),
    };
    let grant = wire::encode_request(permission(2)).map_err(debug)?;
    let inspect = Request::Player(grantor_entity);
    assert_eq!(
        owner.inspection_command(reader, 1, inspect, None).await,
        Reply::refused(6)
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let end = serve_admitted(&mut server, grantor, owner, IDLE_LIVENESS).await;
        let _ = server.shutdown().await;
        end
    };
    let drive = async {
        let cursor = snapshot_commit(&mut client).await?;
        // Read the terminal frame so the fixture can close at a known boundary.
        // The simulated client acknowledges only the preceding snapshot cursor.
        let _ = command(&mut client, grantor, 1, &grant).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(cursor)
    };
    let (end, cursor) = tokio::time::timeout(
        Duration::from_secs(30),
        super::super::fixture::join_two(serve, drive),
    )
    .await?;
    let cursor = cursor?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("grant stream did not return continuity: {end:?}").into());
    };
    assert_eq!(lost.continuity.next_command_id, 2);
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let recovery = RecoverySource::token(2)?;
    let successor = owner
        .resume(ResumeAttempt {
            game_session_id: lost.game_session_id,
            recovery_material: recovery.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
            last_applied_server_sequence: cursor,
            supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    assert_eq!(successor.game_session_id, lost.game_session_id);
    assert_eq!(
        successor.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    assert_eq!(successor.continuity.next_command_id, 2);

    let current = owner.inspection_command(reader, 2, inspect, None).await;
    assert_eq!(current.status, 1, "{current:?}");
    assert_eq!(current.items.len(), 1);
    assert_eq!(current.items[0].slot, 10);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let end = serve_admitted(&mut server, successor, owner, IDLE_LIVENESS).await;
        let _ = server.shutdown().await;
        end
    };
    let drive = async {
        snapshot_commit(&mut client).await?;
        let revoke = wire::encode_request(permission(3)).map_err(debug)?;
        let (status, payload) = command(&mut client, successor, 2, &revoke).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            wire::decode_reply(&payload).map_err(debug)?,
            Reply::refused(8)
        );
        let (status, payload) = command(&mut client, successor, 1, &grant).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(
            wire::decode_reply(&payload).map_err(debug)?,
            Reply::refused(8)
        );
        assert_eq!(
            owner.inspection_command(reader, 3, inspect, None).await,
            Reply::refused(6)
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::super::fixture::join_two(serve, drive),
    )
    .await?;
    result
}

async fn snapshot_commit(client: &mut DuplexStream) -> TestResult<u64> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            return Ok(envelope.server_sequence());
        }
    }
}
