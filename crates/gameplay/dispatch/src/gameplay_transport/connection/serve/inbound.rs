//! Resolve the selected event to a frame, or complete its refresh/probe.

use super::*;

use super::poll::Next;
use oteryn_protocol_oteryn::{read_varint, skip_field};
use std::{fmt::Write, io};
use tokio_rustls::rustls;

fn frame_read_error_event(frames: &FrameReader, error: &io::Error) -> String {
    let (bytes_read, body) = frames.partial_frame();
    let tls = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<rustls::Error>());
    let (kind, closed_by) = match (error.kind(), tls) {
        (_, Some(rustls::Error::AlertReceived(_))) => ("tls_alert", "peer_tls_alert"),
        (_, Some(_)) => ("decode", "local_refusal"),
        (io::ErrorKind::UnexpectedEof, _) => ("eof", "peer_eof"),
        (io::ErrorKind::ConnectionReset, _) => ("reset", "peer_reset"),
        // A full prefix without a body means the reader refused the frame length.
        (io::ErrorKind::InvalidData, _) if bytes_read == 4 && body.is_none() => {
            ("length_limit", "local_refusal")
        }
        _ => ("unknown", "unknown"),
    };
    frame_error_event(kind, closed_by, bytes_read, body)
}

fn frame_decode_error_event(body: &[u8], error: FoundationProtocolError) -> String {
    let kind = match error {
        FoundationProtocolError::UnknownMessageType => "unknown_frame_type",
        FoundationProtocolError::BootstrapLimitExceeded
        | FoundationProtocolError::PayloadLimitExceeded
        | FoundationProtocolError::SnapshotLimitExceeded => "length_limit",
        _ => "decode",
    };
    frame_error_event(kind, "local_refusal", 4 + body.len(), Some(body))
}

fn frame_error_event(
    kind: &str,
    closed_by: &str,
    bytes_read: usize,
    body: Option<&[u8]>,
) -> String {
    let mut event =
        format!("event=frame_error kind={kind} closed_by={closed_by} bytes_read={bytes_read}");
    if let Some(frame_type) = body.and_then(frame_type) {
        let _ = write!(event, " frame_type={frame_type}");
    }
    event
}

// Read only the envelope's message_type field. The rest can be absent or truncated.
fn frame_type(body: &[u8]) -> Option<u32> {
    let mut cursor = 0;
    while cursor < body.len() {
        let key = read_varint(body, &mut cursor).ok()?;
        if key == 8 {
            return u32::try_from(read_varint(body, &mut cursor).ok()?).ok();
        }
        skip_field(body, &mut cursor, (key & 7) as u8).ok()?;
    }
    None
}

pub(super) struct Input {
    pub(super) frame: Vec<u8>,
    pub(super) arrived_while_buffered: bool,
    pub(super) buffered_original: bool,
    pub(super) received_at: tokio::time::Instant,
}

pub(super) async fn receive<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    next: Next,
) -> Result<Option<Input>, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if matches!(
        next,
        Next::Serene | Next::QuestLog | Next::Chat | Next::Combat | Next::Npc
    ) {
        crate::durability::DurabilityRoot::with_background_holder(
            authority.background_operation(receive_inner(stream, authority, session, next)),
        )
        .await
    } else {
        receive_inner(stream, authority, session, next).await
    }
}

async fn receive_inner<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    next: Next,
) -> Result<Option<Input>, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // Filter before a held queue or item-walk/hotkey retransmission peek can
    // treat old source-session bytes as a current successor operation.
    let incoming = match &next {
        Next::Frame(Ok(frame)) | Next::Held(frame, _, _) => Some(frame),
        _ => None,
    };
    if let Some(frame) = incoming {
        match command_session_matches(frame, session.admitted, session.require_session_binding) {
            Ok(false) => return Ok(None),
            Ok(true) => {}
            Err(error) => {
                if matches!(&next, Next::Frame(Ok(_))) {
                    operator_event(&frame_decode_error_event(frame, error));
                }
                return Err(close(stream, session.admitted, error).await);
            }
        }
    }
    let buffered_original = matches!(&next, Next::StepDue);
    let (frame, arrived_while_buffered, received_at) = match next {
        // SPEED-1: the buffered step is due; its frame runs now, before any frame held
        // behind it.
        Next::StepDue => match session.buffered.take() {
            Some(step) => (step.frame, false, tokio::time::Instant::now()),
            None => return Ok(None),
        },
        Next::Held(frame, behind_step, received_at) => (frame, behind_step, received_at),
        Next::ServerMessage => {
            return match tokio::time::timeout(
                session.policy.interval,
                zones_nologout_transport::drain(
                    stream,
                    authority,
                    &mut session.admitted,
                    &mut session.sequence,
                ),
            )
            .await
            {
                Ok(Some(())) => Ok(None),
                Ok(None) => Err(command::disconnected(
                    "inbound.receive_inner.server_messages_drain",
                    "none",
                )),
                Err(_) => Err(ServeEnd::ControlLost("server_message_timeout")),
            };
        }
        Next::Serene => {
            refresh::serene(stream, authority, session).await?;
            return Ok(None);
        }
        Next::QuestLog => {
            refresh::quest_log(stream, authority, session).await?;
            return Ok(None);
        }
        Next::Chat => {
            refresh::chat(stream, authority, session).await?;
            return Ok(None);
        }
        Next::Npc => {
            refresh::npc(stream, authority, session).await?;
            return Ok(None);
        }
        Next::Combat => {
            refresh::combat(stream, authority, session).await?;
            return Ok(None);
        }
        Next::TargetMove => {
            target_move::tick(stream, authority, session).await?;
            return Ok(None);
        }
        Next::Chase => {
            refresh::chase(stream, authority, session).await?;
            return Ok(None);
        }
        Next::Visibility => {
            refresh::visibility(stream, authority, session).await?;
            // Browse observations can outlast the visibility interval. Start the next
            // existing interval after completion so another ready refresh cannot keep
            // winning over buffered steps and client frames in the priority poll.
            if session
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::browse_field::CAPABILITY_BROWSE_FIELD_V1)
                && let Some(refresh) = session.visibility_refresh.as_mut()
            {
                refresh.reset();
            }
            return Ok(None);
        }
        Next::Frame(Ok(frame)) if session.buffered.is_some() => {
            // SPEED-1: read while a step waits in the buffer. A liveness ack is not a command
            // and is answered at once; anything else waits for the buffered step's result.
            let ack = matches!(
                decode_wire_envelope(&frame),
                Ok(envelope) if envelope.connection_generation() == session.generation
                    && envelope.message_type() == MessageType::LivenessAck
            );
            if !ack {
                session
                    .held
                    .push_back((frame, true, tokio::time::Instant::now()));
                return Ok(None);
            }
            match decode_wire_envelope(&frame)
                .and_then(|envelope| envelope.liveness_ack(session.generation))
                .and_then(|ack| {
                    session
                        .liveness
                        .ack_applied(authority, &session.admitted, ack)
                }) {
                Ok(()) => return Ok(None),
                Err(error) => return Err(close(stream, session.admitted, error).await),
            }
        }
        Next::Frame(Ok(frame)) => (frame, false, tokio::time::Instant::now()),
        Next::Frame(Err(error)) => {
            operator_event(&frame_read_error_event(&session.frames, &error));
            let (stage, received, expected) = session.frames.read_progress();
            let refusal = error
                .get_ref()
                .and_then(|cause| cause.downcast_ref::<FoundationProtocolError>())
                .copied();
            crate::gameplay_transport::transport_diagnostic(&format!(
                "inbound_frame_read_failed kind={:?} stage={stage} received={received} expected={expected} reason_code={}",
                error.kind(),
                refusal.map_or(0, FoundationProtocolError::code),
            ));
            if let Some(refusal) = refusal {
                return Err(tokio::time::timeout(
                    session.policy.interval,
                    close(stream, session.admitted, refusal),
                )
                .await
                .unwrap_or(ServeEnd::Disconnected));
            }
            return Err(ServeEnd::failure("frame_read", error.kind()));
        }
        Next::Probe => {
            let mut probe_due = true;
            let deadline = tokio::time::Instant::now() + crate::durability::DB_PASS_DEADLINE;
            let admitted = session.admitted;
            let closed = wait_with_probes(
                stream,
                session,
                &mut probe_due,
                tokio::time::timeout_at(deadline, authority.account_closure_check(admitted)),
            )
            .await?
            .map_err(|_| ServeEnd::Disconnected)?;
            if closed {
                return Err(ServeEnd::Disconnected);
            }
            idle::tick(stream, authority, session, deadline, &mut probe_due).await?;
            if probe_due {
                send_probe(stream, session).await?;
            }
            // Existing periodic display work shares the liveness cadence. No independent
            // achievement timer or timestamp cursor is needed for committed kill/event facts.
            let interval = session.policy.interval;
            let updates = async {
                server_save_countdown_transport::emit(
                    stream,
                    authority,
                    &mut session.admitted,
                    &mut session.sequence,
                )
                .await
                .ok_or_else(|| {
                    command::disconnected("inbound.receive_inner.server_save_countdown", "none")
                })?;
                super::party_membership::refresh(stream, authority, session)
                    .await
                    .ok_or_else(|| {
                        command::disconnected("inbound.receive_inner.party_membership", "none")
                    })?;
                super::native_cues::refresh(stream, authority, session).await?;
                achievement_notices::refresh(stream, authority, session).await
            };
            return match tokio::time::timeout(interval, updates).await {
                Ok(Ok(())) => Ok(None),
                Ok(Err(end)) => Err(end),
                Err(_) => Err(ServeEnd::ControlLost("updates_timeout")),
            };
        }
    };
    Ok(Some(Input {
        frame,
        arrived_while_buffered,
        buffered_original,
        received_at,
    }))
}

/// A probe carries no actor or durable data. It only uses connection-local state.
async fn send_probe<S: AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    let probe_id = match session.liveness.tick() {
        Ok(probe_id) => probe_id,
        Err(LivenessEnd::ControlLost) => return Err(ServeEnd::ControlLost("liveness_missed")),
        Err(LivenessEnd::ProbesExhausted) => return Err(ServeEnd::Disconnected),
    };
    let probe =
        encode_liveness_probe(session.generation, probe_id).map_err(|_| ServeEnd::Disconnected)?;
    match tokio::time::timeout(session.policy.interval, write_frame(stream, &probe)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(ServeEnd::failure("probe_write", error.kind())),
        Err(_) => Err(ServeEnd::ControlLost("probe_write_timeout")),
    }
}

/// Service the control cadence while an owner is pending. Commands retain their
/// arrival time and order, and reach the normal ingress only after the owner finishes.
pub(super) async fn wait_with_probes<S, T>(
    stream: &mut S,
    session: &mut ServeState,
    probe_due: &mut bool,
    work: impl Future<Output = T>,
) -> Result<T, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut work = std::pin::pin!(work);
    loop {
        let serviced = tokio::select! {
            biased;
            result = &mut work => return Ok(result),
            _ = async {
                if !*probe_due {
                    session.cadence.tick().await;
                }
            } => {
                *probe_due = false;
                send_probe(stream, session).await
            },
            frame = session.frames.next(stream),
                if session.held.len() < MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP =>
            {
                hold_or_ack(stream, session, frame).await
            }
        };
        if let Err(end) = serviced {
            // A closing account may already have begun its terminal release.
            // Give the bounded owner future its existing reconciliation window.
            work.await;
            return Err(end);
        }
    }
}

async fn hold_or_ack<S: AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
    frame: std::io::Result<Vec<u8>>,
) -> Result<(), ServeEnd> {
    let frame = frame.map_err(|_| ServeEnd::Disconnected)?;
    match decode_wire_envelope(&frame) {
        Ok(envelope) if envelope.message_type() == MessageType::LivenessAck => {
            if let Err(error) = envelope
                .liveness_ack(session.generation)
                .and_then(|ack| session.liveness.ack(ack.probe_id))
            {
                return Err(close(stream, session.admitted, error).await);
            }
        }
        _ => session.held.push_back((
            frame,
            session.buffered.is_some(),
            tokio::time::Instant::now(),
        )),
    }
    Ok(())
}

#[cfg(test)]
#[path = "inbound_tests.rs"]
mod tests;
