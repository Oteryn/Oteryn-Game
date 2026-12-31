//! Resolve the selected event to a frame, or complete its refresh/probe.

use super::*;

use super::poll::Next;
use oteryn_protocol_oteryn::{read_varint, skip_field};
use std::{fmt::Write, io};
use tokio_rustls::rustls;

/// A paced step that wakes this much after its turn is seen as a stop.
const SLOW_STEP_WAKE: std::time::Duration = std::time::Duration::from_millis(250);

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
    let mut event = frame_error_event(kind, closed_by, bytes_read, body);
    let (prefix, pending) = frames.pending_frame();
    let frame_length = <[u8; 4]>::try_from(prefix).map_or_else(
        |_| "unavailable".to_owned(),
        |bytes| u32::from_be_bytes(bytes).to_string(),
    );
    let command_type = decode_wire_envelope(pending)
        .and_then(|envelope| envelope.client_command(envelope.connection_generation()))
        .map_or_else(
            |_| "unavailable".to_owned(),
            |command| command.command_type.to_string(),
        );
    // InvalidData alone cannot distinguish a transport error from a refused prefix.
    match error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<FoundationProtocolError>())
    {
        Some(FoundationProtocolError::MalformedFrame) => event.push_str(" frame_error=bad_length"),
        Some(FoundationProtocolError::FrameTooLarge) => event.push_str(" frame_error=oversize"),
        _ if error.kind() == io::ErrorKind::UnexpectedEof => event.push_str(" frame_error=eof"),
        _ => {
            let _ = write!(event, " frame_error=io io_kind={:?}", error.kind());
        }
    }
    let decode_error = error.to_string().replace(char::is_whitespace, "_");
    let _ = write!(
        event,
        " command_type={command_type} frame_length={frame_length} decode_error={decode_error}"
    );
    event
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
    pub(super) admission: Option<Box<FrameAdmission>>,
    pub(super) received_at: tokio::time::Instant,
    pub(super) dispatched_at: tokio::time::Instant,
    pub(super) deadline: tokio::time::Instant,
    pub(super) holder_waiter: Option<crate::durability::HolderWaiter>,
    pub(super) park: Option<ParkWake>,
    pub(super) write: crate::gameplay_transport::WriteState,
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
    let background = matches!(
        next,
        Next::Serene | Next::QuestLog | Next::Chat | Next::ChatLines | Next::Combat | Next::Npc
    );
    let work = start_receive_inner(stream, authority, session, next);
    if background {
        crate::durability::DurabilityRoot::with_background_holder(
            authority.background_operation(work),
        )
        .await
    } else {
        work.await
    }
}

// Construct the inbound future off the wrapper's poll frame. Background holder
// scopes carry only its pointer, even when refresh work retains large state.
#[inline(never)]
fn start_receive_inner<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    next: Next,
) -> std::pin::Pin<Box<impl Future<Output = Result<Option<Input>, ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(receive_inner(stream, authority, session, next))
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
        if let Some(replay) =
            super::super::fast_reconnect_exchange::replay_for(frame, session.admitted)
        {
            if let Some((acceptance, deadline)) = replay {
                match tokio::time::timeout_at(
                    deadline,
                    authority.reconnect_controller_current(session.admitted),
                )
                .await
                {
                    Ok(true) => {}
                    Ok(false) => return Err(ServeEnd::Disconnected),
                    Err(_) => return Ok(None),
                }
                let mut started = false;
                match tokio::time::timeout_at(
                    deadline,
                    crate::gameplay_transport::tcp_tls::write_frame_with_progress(
                        stream,
                        &acceptance,
                        &mut started,
                    ),
                )
                .await
                {
                    Ok(Ok(())) => {}
                    Err(_) if !started => {}
                    Err(_) => {
                        crate::gameplay_transport::tcp_tls::record_write_timeout();
                        return Err(ServeEnd::Disconnected);
                    }
                    Ok(Err(_)) => return Err(ServeEnd::Disconnected),
                }
            }
            return Ok(None);
        }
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
    let buffered_original = matches!(&next, Next::StepDue(_));
    let (frame, arrived_while_buffered, received_at, timing, holder_waiter, park, write, admission) =
        match next {
            // SPEED-1: the buffered step is due; its frame runs now, before any frame held
            // behind it.
            Next::StepDue(wake) => match session.buffered.take() {
                Some(step) => {
                    let late = step.due.elapsed();
                    if step.paced && late >= SLOW_STEP_WAKE {
                        operator_event(&format!("event=step_due_late ms={}", late.as_millis()));
                    }
                    let timing = wake.command_timing(
                        step.received_at,
                        step.deadline,
                        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                    );
                    (
                        step.frame,
                        false,
                        step.received_at,
                        timing,
                        step.holder_waiter,
                        Some(wake),
                        step.write,
                        Some(step.admission),
                    )
                }
                None => return Ok(None),
            },
            Next::Held(frame, behind_step, received_at) => {
                // SQL backoff and holder waits start when the command becomes dispatchable.
                let dispatched_at = tokio::time::Instant::now();
                let timing = (
                    dispatched_at,
                    dispatched_at + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                );
                (
                    frame,
                    behind_step,
                    received_at,
                    timing,
                    None,
                    None,
                    crate::gameplay_transport::WriteState::not_issued(),
                    None,
                )
            }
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
                    Ok(None) => Err(ServeEnd::Disconnected),
                    Err(_) => {
                        crate::gameplay_transport::tcp_tls::record_write_timeout();
                        Err(ServeEnd::ControlLost("server_message_timeout"))
                    }
                };
            }
            Next::PartyIcons => {
                party_skull::refresh(stream, authority, session, true).await?;
                return Ok(None);
            }
            Next::PartyNotice => {
                super::party_membership::refresh(stream, authority, session).await?;
                return Ok(None);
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
            Next::ChatLines => {
                refresh::chat_lines(stream, authority, session).await?;
                return Ok(None);
            }
            Next::Npc => {
                refresh::npc(stream, authority, session).await?;
                return Ok(None);
            }
            Next::CombatUnlock => {
                refresh::combat_unlock(stream, authority, session).await?;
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
            Next::Frame(Ok(frame))
                if let Some(paced) = session.buffered.as_ref().map(|step| step.paced) =>
            {
                // Classify retries before the buffered command can evict the retained result.
                let ack = matches!(
                    decode_wire_envelope(&frame),
                    Ok(envelope) if envelope.connection_generation() == session.generation
                        && envelope.message_type() == MessageType::LivenessAck
                );
                if !ack {
                    if let Ok(command) = decode_wire_envelope(&frame)
                        .and_then(|envelope| envelope.client_command(session.generation))
                        && command::consume_duplicate(stream, authority, session, command).await?
                    {
                        return Ok(None);
                    }
                    session
                        .held
                        .push_back((frame, paced, tokio::time::Instant::now()));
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
            Next::Frame(Ok(frame)) => {
                let received_at = tokio::time::Instant::now();
                (
                    frame,
                    false,
                    received_at,
                    (
                        received_at,
                        received_at + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                    ),
                    None,
                    None,
                    crate::gameplay_transport::WriteState::not_issued(),
                    None,
                )
            }
            Next::Frame(Err(error)) => {
                use std::io::ErrorKind;

                let (prefix, _) = session.frames.pending_frame();
                operator_event(&frame_read_error_event(&session.frames, &error));

                let source = error.get_ref();
                if let Some(protocol_error) =
                    source.and_then(|source| source.downcast_ref::<FoundationProtocolError>())
                {
                    return Err(close(stream, session.admitted, *protocol_error).await);
                }
                if error.kind() == ErrorKind::UnexpectedEof {
                    if !prefix.is_empty() {
                        return Err(ServeEnd::Closed(FoundationProtocolError::MalformedFrame));
                    }
                    // FrameReader synthesizes a bare EOF for a clean read of zero bytes.
                    // TLS can instead report an I/O error with the close_notify diagnostic.
                    if source.is_none() {
                        return Err(ServeEnd::Disconnected);
                    }
                }
                return Err(ServeEnd::FrameReadFailed(error.kind()));
            }
            Next::Probe => {
                session.team_finder_lapse_retired = authority
                    .retire_lapsed_team_finder_listing(
                        session.admitted,
                        session.team_finder_lapse_retired,
                    )
                    .await;
                let mut probe_due = true;
                let admitted = session.admitted;
                let deadline = tokio::time::Instant::now() + crate::durability::DB_PASS_DEADLINE;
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
                    .ok_or(ServeEnd::Disconnected)?;
                    super::native_cues::refresh(stream, authority, session).await?;
                    achievement_notices::refresh(stream, authority, session).await
                };
                return match tokio::time::timeout(interval, updates).await {
                    Ok(Ok(())) => Ok(None),
                    Ok(Err(end)) => Err(end),
                    Err(_) => {
                        crate::gameplay_transport::tcp_tls::record_transport_timeout("updates");
                        Err(ServeEnd::ControlLost("updates_timeout"))
                    }
                };
            }
        };
    let (dispatched_at, deadline) = timing;
    Ok(Some(Input {
        frame,
        arrived_while_buffered,
        buffered_original,
        admission,
        received_at,
        dispatched_at,
        deadline,
        holder_waiter,
        park,
        write,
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
        Ok(Err(_)) => Err(ServeEnd::Disconnected),
        Err(_) => {
            crate::gameplay_transport::tcp_tls::record_write_timeout();
            Err(ServeEnd::ControlLost("probe_write_timeout"))
        }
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
        Ok(envelope) if session.liveness.answers_previous_scope(&envelope) => {}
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
            session.buffered.as_ref().is_some_and(|step| step.paced),
            tokio::time::Instant::now(),
        )),
    }
    Ok(())
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "inbound_tests.rs"]
mod tests;

#[test]
fn frame_read_failed_logs_error_kind() {
    let frames = FrameReader::default();
    for (error, expected) in [
        (
            io::Error::from(io::ErrorKind::ConnectionReset),
            "frame_error=io io_kind=ConnectionReset",
        ),
        (
            io::Error::from(io::ErrorKind::InvalidData),
            "frame_error=io io_kind=InvalidData",
        ),
        (
            io::Error::from(io::ErrorKind::UnexpectedEof),
            "frame_error=eof",
        ),
        (
            io::Error::new(
                io::ErrorKind::InvalidData,
                FoundationProtocolError::MalformedFrame,
            ),
            "frame_error=bad_length",
        ),
        (
            io::Error::new(
                io::ErrorKind::InvalidData,
                FoundationProtocolError::FrameTooLarge,
            ),
            "frame_error=oversize",
        ),
    ] {
        let event = frame_read_error_event(&frames, &error);
        assert!(event.contains(expected), "{event}");
    }
}
