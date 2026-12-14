use super::super::{TestResult, fixture::debug};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted},
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    CharacterId, MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
    world_object::{UseDisposition, decode_use_result},
    world_spatial::{StepDisposition, decode_step_result},
};
use oteryn_session::{Admission, Session};
use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

struct RecordedPeer {
    stream: DuplexStream,
    sent: Vec<u8>,
}

impl AsyncRead for RecordedPeer {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for RecordedPeer {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(context, buffer);
        if let Poll::Ready(Ok(written)) = result {
            self.sent.extend_from_slice(&buffer[..written]);
        }
        result
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

pub(super) async fn with_wire_trace(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    quest_door: bool,
    drive: impl AsyncFnOnce(Session<DuplexStream>) -> TestResult,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("M06 client item fence")?;
    let (mut server, client) = tokio::io::duplex(256 * 1024);
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bootstrap)?.message_type(),
            MessageType::ClientBootstrap
        );
        let selected = admitted.continuity.selected_capabilities;
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: selected.as_slice(),
        })?;
        write_frame(&mut server, &accepted).await?;
        let mut recorder = RecordedPeer {
            stream: server,
            sent: Vec::new(),
        };
        let end = serve_admitted(&mut recorder, admitted, owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(recorder.sent)
    };
    let driving = async {
        let peer = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                admission_material: b"committed M06 fixture",
                client_build_id: "m06-recorded-native-client",
                supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        drive(peer).await
    };
    let (recorded, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    let first_refusal = if quest_door {
        UseDisposition::Locked
    } else {
        UseDisposition::KeyMismatch
    };
    assert_wire_replies(
        &recorded,
        first_refusal,
        admitted.continuity.next_command_id,
    )
}

fn assert_wire_replies(
    mut recorded: &[u8],
    first_refusal: UseDisposition,
    first_command: u64,
) -> TestResult {
    let mut seen = Vec::new();
    while !recorded.is_empty() {
        let (size, body) = recorded
            .split_at_checked(4)
            .ok_or("recorded frame length")?;
        let size = usize::try_from(u32::from_be_bytes(size.try_into()?))?;
        let (frame, next) = body
            .split_at_checked(size)
            .ok_or("truncated recorded frame")?;
        recorded = next;
        let envelope = decode_wire_envelope(frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
            assert_eq!(reply.command_id, first_command + u64::try_from(seen.len())?);
            let disposition = match seen.len() {
                0 | 2 => decode_use_result(reply.payload).map_err(debug)? as u8,
                1 | 3 => decode_step_result(reply.payload).map_err(debug)? as u8,
                _ => return Err("unexpected M06 command result".into()),
            };
            seen.push(disposition);
        }
    }
    assert_eq!(
        seen,
        [
            first_refusal as u8,
            StepDisposition::Blocked as u8,
            UseDisposition::Committed as u8,
            StepDisposition::Moved as u8,
        ]
    );
    Ok(())
}
