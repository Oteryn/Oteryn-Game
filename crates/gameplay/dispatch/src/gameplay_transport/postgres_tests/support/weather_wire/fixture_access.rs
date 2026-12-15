//! Test-only access to the existing production-connection fixture; no second harness.

use super::TestResult;

fn debug(value: impl std::fmt::Debug) -> String {
    format!("{value:?}")
}
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn as wire;

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

pub(crate) async fn serve_input(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    input: &[u8],
) -> TestResult<(String, Vec<u8>)> {
    let (end, output) = serve_input_session(owner, admitted, input).await?;
    Ok((format!("{end:?}"), output))
}

pub(in super::super) async fn serve_input_session(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    input: &[u8],
) -> TestResult<(ConnectionEnd, Vec<u8>)> {
    let (mut server, mut client): (DuplexStream, DuplexStream) = tokio::io::duplex(1 << 20);
    client.write_all(input).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    Ok((end, output))
}

/// Join the fixture's committed lease through Session, then exchange live dispatch frames.
pub(crate) async fn with_client<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    character: wire::CharacterId,
    exercise: impl AsyncFnOnce(oteryn_session::Session<tokio::io::DuplexStream>) -> TestResult<T>,
) -> TestResult<T> {
    use crate::gameplay_transport::connection::ConnectionEnd;
    use std::time::Duration;

    let (mut server, stream) = tokio::io::duplex(256 * 1024);
    let capabilities = admitted.continuity.selected_capabilities.as_slice();
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)
                .map_err(debug)?
                .message_type(),
            wire::MessageType::ClientBootstrap,
        );
        let acceptance = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: capabilities,
        })
        .map_err(debug)?;
        write_frame(&mut server, &acceptance).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let session = oteryn_session::Session::admit(
            stream,
            oteryn_session::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: character,
                admission_material: b"committed fixture admission",
                client_build_id: "ce2e-s",
                supported_capabilities: capabilities,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        exercise(session).await
    };
    let (end, result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenDisconnected(_) | ConnectionEnd::AdmittedThenLoggedOut(_)
        ),
        "{end:?}"
    );
    Ok(result)
}
