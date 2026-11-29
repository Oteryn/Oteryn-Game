//! Drive an admitted production session over an immutable captured transcript.
use crate::{Admission, Session};
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, Join, ReadBuf};

type ReplayResult<T> = Result<T, Box<dyn std::error::Error>>;

/// The capture ends at a deliberate observation boundary, so no network EOF is fabricated.
pub struct CaptureReader<'a>(&'a [u8]);

impl AsyncRead for CaptureReader<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.0.is_empty() {
            return Poll::Pending;
        }
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

pub type ReplaySession<'a, 'wire> = Session<Join<&'a mut CaptureReader<'wire>, &'a mut Vec<u8>>>;

pub async fn replay_production_path<R>(
    server_wire: &[u8],
    expected_commands: &[u8],
    admission: Admission<'_>,
    drive_ui: impl AsyncFnOnce(&mut ReplaySession<'_, '_>) -> ReplayResult<R>,
) -> ReplayResult<R> {
    if server_wire.is_empty() || expected_commands.is_empty() {
        return Err("production replay requires captured frames and commands".into());
    }
    let mut unread = CaptureReader(server_wire);
    let mut outgoing = Vec::new();
    let rendered = {
        let mut session =
            Session::admit(tokio::io::join(&mut unread, &mut outgoing), admission).await?;
        drive_ui(&mut session).await?
    };
    if !unread.0.is_empty() {
        return Err(format!("production replay left {} unread bytes", unread.0.len()).into());
    }
    let mut sent = outgoing.as_slice();
    crate::read_frame(&mut sent).await?;
    if outbound_transcript(sent).await? != outbound_transcript(expected_commands).await? {
        return Err(
            "production replay commands or probe acknowledgements differ from capture".into(),
        );
    }
    Ok(rendered)
}

#[derive(Default, PartialEq, Eq)]
struct OutboundTranscript {
    commands: Vec<Vec<u8>>,
    acknowledgements: Vec<Vec<u8>>,
}

async fn outbound_transcript(mut bytes: &[u8]) -> ReplayResult<OutboundTranscript> {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};
    let mut transcript = OutboundTranscript::default();
    while !bytes.is_empty() {
        let frame = crate::read_frame(&mut bytes).await?;
        let envelope = decode_wire_envelope(&frame)?;
        let generation = envelope.connection_generation();
        match envelope.message_type() {
            MessageType::ClientCommand => {
                envelope.client_command(generation)?;
                transcript.commands.push(frame);
            }
            MessageType::LivenessAck => {
                let ack = envelope.liveness_ack(generation)?;
                if ack.last_applied_server_sequence.is_none() {
                    return Err(
                        "production replay acknowledgement omitted the sequence hint".into(),
                    );
                }
                // A passive pump can acknowledge a probe before the next command is
                // sent, while the command reader can encounter it after sending.
                transcript.acknowledgements.push(frame);
            }
            _ => return Err("unexpected outbound production replay frame".into()),
        }
    }
    if transcript.commands.is_empty() {
        return Err("production replay requires at least one gameplay command".into());
    }
    Ok(transcript)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command, encode_liveness_ack};

    async fn wire(frames: &[Vec<u8>]) -> ReplayResult<Vec<u8>> {
        let mut bytes = Vec::new();
        for frame in frames {
            crate::write_frame(&mut bytes, frame).await?;
        }
        Ok(bytes)
    }

    #[test]
    fn playback_matches_exact_commands_and_acks_across_pump_boundaries() -> ReplayResult<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let command = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type: 9,
                        payload: &[1],
                    },
                )?;
                let changed = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type: 9,
                        payload: &[2],
                    },
                )?;
                let reference = wire(&[command.clone(), encode_liveness_ack(1, 7, 4)?]).await?;
                let reference = outbound_transcript(&reference).await?;
                let equivalent = wire(&[encode_liveness_ack(1, 7, 4)?, command.clone()]).await?;
                assert!(reference == outbound_transcript(&equivalent).await?);
                for changed in [
                    wire(&[changed, encode_liveness_ack(1, 7, 4)?]).await?,
                    wire(&[command.clone(), encode_liveness_ack(1, 8, 4)?]).await?,
                    wire(&[command.clone(), encode_liveness_ack(1, 7, 5)?]).await?,
                    wire(&[command]).await?,
                ] {
                    assert!(reference != outbound_transcript(&changed).await?);
                }
                Ok(())
            })
    }
}
