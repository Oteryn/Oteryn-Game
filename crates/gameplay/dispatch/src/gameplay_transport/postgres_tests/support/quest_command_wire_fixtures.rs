//! One command over the real admitted connection. It is kept apart from the quest world so that
//! a test that only sends commands does not compile every quest fixture.

use super::TestResult;
use super::fixture::debug;
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::connection::{AdmittedSession, ConnectionEnd};
use oteryn_protocol_oteryn::world_object::UseDisposition;

// Construct the whole connection future outside the shared quest scenario's poll frame.
#[inline(never)]
pub(super) fn boxed_quest_connection<'wire>(
    server: &'wire mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    admitted: AdmittedSession,
    owner: &'wire crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> std::pin::Pin<
    Box<
        impl std::future::Future<Output = crate::gameplay_transport::connection::ConnectionEnd> + 'wire,
    >,
> {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};

    Box::pin(serve_admitted(server, admitted, owner, IDLE_LIVENESS))
}

pub(super) async fn wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<Vec<u8>> {
    wire_with_achievement_status(owner, admitted, id, kind, payload, None).await
}

pub(super) async fn wire_with_achievement_status(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
    expected: Option<&'static str>,
) -> TestResult<Vec<u8>> {
    wire_with_server(owner, admitted, id, kind, payload, expected, |server| {
        server
    })
    .await
}

/// Drive the original wire after this fixture's post-snapshot holder is ready.
pub(super) async fn wire_when_ready(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<Vec<u8>> {
    wire_with_server(owner, admitted, id, kind, payload, None, |server| {
        super::wire_ready_fixtures::ready_input(server, owner.root)
    })
    .await
}

#[derive(Debug)]
pub(super) struct NoCommandResult {
    id: u64,
    kind: u32,
    pub(super) end: ConnectionEnd,
}

impl std::fmt::Display for NoCommandResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "quest wire command={} type={} end={:?}: no command result",
            self.id, self.kind, self.end,
        )
    }
}

impl std::error::Error for NoCommandResult {}

async fn wire_with_server<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
    expected: Option<&'static str>,
    serve_on: impl FnOnce(tokio::io::DuplexStream) -> S,
) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::tutorial_notices::{
        STATE_DOMAIN_TUTORIAL_NOTICES, TutorialNotice, decode_tutorial_notice,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: id,
            command_type: kind,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let (server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&u32::try_from(frame.len())?.to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    // Keep the transport alive while a paced command is buffered. Closing its write half
    // before the result correctly disconnects a real client before the queued step runs.
    let receiving = async move {
        let mut result = None;
        let mut status_seen = false;
        loop {
            let mut prefix = [0; 4];
            if client.read(&mut prefix[..1]).await? == 0 {
                break;
            }
            client.read_exact(&mut prefix[1..]).await?;
            let mut frame = vec![0; u32::from_be_bytes(prefix) as usize];
            client.read_exact(&mut frame).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let command = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(command.command_id, id);
                result = Some(command.payload.to_vec());
                // A busy holder defers the award line to the next cadence: stay for it.
                if expected.is_none() {
                    client.shutdown().await?;
                }
            } else if envelope.message_type() == MessageType::ProtocolError
                && kind == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
            {
                // A stale targeted USE is answered by the map resync control, not by a result
                // (serve/command.rs). The session reads it as StaleState (command_result.rs).
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(error.related_command_id, id, "protocol error {error:?}");
                assert_eq!(
                    error.error_code,
                    crate::foundation::FoundationProtocolError::StateRevisionMismatch.code()
                );
                assert_eq!(
                    error.disposition,
                    oteryn_protocol_oteryn::ProtocolDisposition::ResyncRequired
                );
                result = Some(
                    oteryn_protocol_oteryn::world_object::encode_use_result(
                        UseDisposition::StaleState,
                    )
                    .map_err(debug)?,
                );
                client.shutdown().await?;
            } else if let Some(expected) = expected
                && result.is_some()
                && envelope.message_type() == MessageType::StateDelta
            {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                    .map_err(debug)?;
                let mut awarded = false;
                if delta.domain_id == STATE_DOMAIN_TUTORIAL_NOTICES
                    && let TutorialNotice::StatusText(text) =
                        decode_tutorial_notice(delta.payload).map_err(debug)?
                    && text.starts_with("Congratulations! You earned the achievement ")
                {
                    assert!(!status_seen, "the award emits one status line");
                    assert_eq!(text, expected);
                    awarded = true;
                }
                if awarded {
                    status_seen = true;
                    client.shutdown().await?;
                }
            }
        }
        assert!(
            expected.is_none() || status_seen,
            "achievement status was not delivered, result {result:?}"
        );
        Ok(result)
    };
    let reader = tokio::spawn(async move {
        let result: TestResult<Option<Vec<u8>>> = receiving.await;
        result.map_err(|error| error.to_string())
    });
    let mut server = serve_on(server);
    let end = boxed_quest_connection(&mut server, *admitted, owner).await;
    if let ConnectionEnd::AdmittedThenClosed(_, error) = &end {
        eprintln!("quest wire connection closed: {error:?}");
    }
    drop(server);
    let result = reader.await?;
    if let ConnectionEnd::AdmittedThenDisconnected(a) | ConnectionEnd::AdmittedThenClosed(a, _) =
        end
    {
        *admitted = a;
    }
    match result {
        Ok(Some(payload)) => Ok(payload),
        Ok(None) => Err(NoCommandResult { id, kind, end }.into()),
        Err(error) => {
            Err(format!("quest wire command={id} type={kind} end={end:?}: {error}").into())
        }
    }
}
