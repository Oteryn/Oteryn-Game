use super::TestResult;
use super::fixture::{debug, id};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn as wire;

// Some shards carry no client-runtime cases.
#[allow(dead_code)]
pub(super) async fn play(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    drive: impl AsyncFnOnce(oteryn_session::Session<tokio::io::DuplexStream>) -> TestResult,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session};
    use std::time::Duration;

    let (mut server, client) = tokio::io::duplex(1 << 20);
    let continuity = admitted.continuity;
    let serving = async {
        // The fixture has already acquired the PostgreSQL controller. Only bootstrap
        // acceptance is supplied here. Dispatch writes every snapshot and gameplay frame.
        read_frame(&mut server).await?;
        let acceptance = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: continuity.connection_generation,
            current_server_sequence: continuity.server_sequence,
            next_command_id: continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &acceptance).await?;
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok(())
    };
    let driving = async {
        let session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(41)).map_err(debug)?,
                admission_material: b"client e2e fixture",
                client_build_id: "client-e2e",
                supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        drive(session).await
    };
    tokio::time::timeout(Duration::from_secs(45), async {
        tokio::try_join!(Box::pin(driving), Box::pin(serving))?;
        Ok(())
    })
    .await?
}

// Some client-runtime shards only exercise synchronous command results.
#[allow(dead_code)]
pub(super) async fn wait_for(
    session: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    ready: impl Fn(&oteryn_session::Session<tokio::io::DuplexStream>) -> bool,
) -> TestResult {
    use std::time::Duration;

    tokio::time::timeout(Duration::from_secs(5), async {
        while !ready(session) {
            session.service_liveness(Duration::from_millis(20)).await?;
        }
        Ok(())
    })
    .await?
}
