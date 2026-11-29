//! Framing and exchange validation shared by session features.
use super::*;

/// A validated, correlated `CommandResult` with its typed payload still undecoded.
pub(super) struct ReceivedResult {
    pub(super) command_id: u64,
    pub(super) status: CommandStatus,
    pub(super) server_sequence: u64,
    pub(super) payload: Vec<u8>,
}

/// Checks a decoded `StateDelta` carries the registered `delta_type` and is based on exactly the
/// stored revision.
pub(super) fn check_delta(
    delta: &oteryn_protocol_oteryn::StateDeltaView<'_>,
    delta_type: u32,
    applied_revision: u64,
) -> Result<(), SessionError> {
    if delta.delta_type != delta_type {
        return Err(SessionError::UnregisteredDeltaType {
            domain_id: delta.domain_id,
            delta_type: delta.delta_type,
        });
    }
    if delta.base_revision != applied_revision {
        return Err(SessionError::StateRevisionMismatch {
            domain_id: delta.domain_id,
            expected_base: applied_revision,
            actual_base: delta.base_revision,
        });
    }
    Ok(())
}

/// A validated `StateDelta` with its domain-typed payload still undecoded.
pub(super) struct RawDelta {
    pub(super) server_sequence: u64,
    pub(super) base_revision: u64,
    pub(super) new_revision: u64,
    pub(super) payload: Vec<u8>,
}

/// Reads one bounded frame expected to be `expected` (`SnapshotBegin` or `SnapshotCommit`),
/// checks its envelope `connection_generation` matches the admitted session's, and returns its
/// `snapshot_id` (`decode_snapshot_id`) for the caller to correlate against `SnapshotBegin`'s.
pub(super) async fn read_snapshot_marker<S: SessionStream>(
    stream: &mut S,
    deadline: Duration,
    label: &'static str,
    expected: MessageType,
    session_generation: u64,
) -> Result<u64, SessionError> {
    let frame = bounded(deadline, label, read_frame(stream)).await?;
    let envelope = decode_wire_envelope(&frame)?;
    // Post-admission server traffic, same rules as `SnapshotBegin`/`SnapshotChunk`.
    envelope.validate(Direction::ServerToClient, true)?;
    if envelope.message_type() != expected {
        return Err(SessionError::UnexpectedMessage {
            expected,
            actual: envelope.message_type(),
        });
    }
    if envelope.connection_generation() != session_generation {
        return Err(SessionError::ConnectionGenerationMismatch {
            expected: session_generation,
            actual: envelope.connection_generation(),
        });
    }
    Ok(decode_snapshot_id(envelope.payload())?)
}

/// Bounds `future` by `deadline`, mapping an elapsed deadline to `SessionError::Timeout(label)`
/// and any inner error through `SessionError`'s existing `From` conversions.
pub(super) async fn bounded<T, E, F>(
    deadline: Duration,
    label: &'static str,
    future: F,
) -> Result<T, SessionError>
where
    F: Future<Output = Result<T, E>>,
    SessionError: From<E>,
{
    match tokio::time::timeout(deadline, future).await {
        Ok(result) => result.map_err(SessionError::from),
        Err(_elapsed) => Err(SessionError::Timeout(label)),
    }
}

/// Writes one length-prefixed frame. Generic over the stream type (client or server side of any
/// transport) so a fake peer can frame with the exact same code the session uses.
pub async fn write_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    body: &[u8],
) -> Result<(), SessionError> {
    write_framed_bytes(stream, body).await.map(|_| ())
}

pub(super) async fn write_client_command_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    body: &[u8],
) -> Result<(), SessionError> {
    let prefix = write_framed_bytes(stream, body).await?;
    record_qualification_command(&prefix, body);
    Ok(())
}

async fn write_framed_bytes<S: AsyncWrite + Unpin>(
    stream: &mut S,
    body: &[u8],
) -> Result<[u8; 4], SessionError> {
    let prefix = FrameLength::new(
        u32::try_from(body.len()).map_err(|_error| FoundationProtocolError::FrameTooLarge)?,
    )?
    .to_prefix();
    stream.write_all(&prefix).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(prefix)
}

/// Record post-admission client frame metadata for opt-in qualification diagnostics.
pub(super) fn trace_client_frame(body: &[u8], generation: u64, selected: &[u32]) {
    if std::env::var_os("OTERYN_QUALIFICATION_TRACE_CLIENT_FRAMES").as_deref()
        != Some(std::ffi::OsStr::new("1"))
    {
        return;
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let header = decode_wire_envelope(body);
    let detail = match header {
        Ok(envelope) if envelope.message_type() == MessageType::ClientCommand => {
            match envelope.client_command(generation) {
                Ok(command) => {
                    let validation = match command.command_type {
                        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT => {
                            if attack::decode_attack_target_intent(command.payload).is_ok() {
                                "attack_valid"
                            } else {
                                "attack_malformed"
                            }
                        }
                        world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                            if world_spatial::decode_step_intent_selected(selected, command.payload)
                                .is_ok()
                            {
                                "step_valid"
                            } else {
                                "step_malformed"
                            }
                        }
                        _ => "command_envelope_valid",
                    };
                    format!(
                        "kind=ClientCommand id={} type={} validation={validation}",
                        command.command_id, command.command_type
                    )
                }
                Err(error) => format!("kind=ClientCommand validation={error:?}"),
            }
        }
        Ok(envelope) if envelope.message_type() == MessageType::LivenessAck => {
            match envelope.liveness_ack(generation) {
                Ok(ack) => format!(
                    "kind=LivenessAck probe={} last_applied={:?} validation=ack_valid",
                    ack.probe_id, ack.last_applied_server_sequence
                ),
                Err(error) => format!("kind=LivenessAck validation={error:?}"),
            }
        }
        Ok(envelope) => format!("kind={:?}", envelope.message_type()),
        Err(error) => format!("kind=unknown validation={error:?}"),
    };
    eprintln!(
        "QUALIFICATION_CLIENT_FRAME ts={ts} generation={generation} bytes={} {detail}",
        body.len()
    );
}

const QUALIFICATION_TRANSCRIPT_LIMIT: usize = 32 * 1024 * 1024;

tokio::task_local! {
    static QUALIFICATION_TRANSCRIPT: std::cell::RefCell<Option<Vec<u8>>>;
}

/// Retain original received frames for one qualification journey on the current task.
pub async fn with_qualification_transcript<T>(journey: impl Future<Output = T>) -> T {
    QUALIFICATION_TRANSCRIPT
        .scope(std::cell::RefCell::new(Some(Vec::new())), journey)
        .await
}

/// Finish the current transcript. An absent scope or overflow denies qualification.
pub fn take_qualification_transcript() -> Option<Vec<u8>> {
    QUALIFICATION_TRANSCRIPT
        .try_with(|capture| capture.borrow_mut().take())
        .ok()
        .flatten()
}

tokio::task_local! {
    static QUALIFICATION_COMMANDS: std::cell::RefCell<Option<Vec<u8>>>;
}

/// Retain original written ClientCommand frames, excluding admission and liveness frames.
pub async fn with_qualification_command_transcript<T>(journey: impl Future<Output = T>) -> T {
    QUALIFICATION_COMMANDS
        .scope(std::cell::RefCell::new(Some(Vec::new())), journey)
        .await
}

/// Finish the current written-command capture. Absence or overflow denies qualification.
pub fn take_qualification_command_transcript() -> Option<Vec<u8>> {
    QUALIFICATION_COMMANDS
        .try_with(|capture| capture.borrow_mut().take())
        .ok()
        .flatten()
}

/// Copies the original payload of a command written by the captured client session.
pub fn qualification_written_command_payload(
    command_id: u64,
    command_type: u32,
) -> Option<Vec<u8>> {
    QUALIFICATION_COMMANDS
        .try_with(|capture| {
            let capture = capture.borrow();
            let mut bytes = capture.as_deref()?;
            while !bytes.is_empty() {
                let length = FrameLength::from_prefix(bytes.get(..4)?).ok()?;
                let end = 4 + length.get() as usize;
                let envelope = decode_wire_envelope(bytes.get(4..end)?).ok()?;
                let command = envelope
                    .client_command(envelope.connection_generation())
                    .ok()?;
                if command.command_id == command_id {
                    return (command.command_type == command_type)
                        .then(|| command.payload.to_vec());
                }
                bytes = &bytes[end..];
            }
            None
        })
        .ok()
        .flatten()
}

fn record_qualification_command(prefix: &[u8; 4], body: &[u8]) {
    let _ = QUALIFICATION_COMMANDS.try_with(|capture| {
        let mut capture = capture.borrow_mut();
        if let Some(bytes) = capture.as_mut() {
            if bytes.len() + prefix.len() + body.len() > QUALIFICATION_TRANSCRIPT_LIMIT {
                *capture = None;
            } else {
                bytes.extend_from_slice(prefix);
                bytes.extend_from_slice(body);
            }
        }
    });
}

/// Reads one length-prefixed frame body (bounded by `FrameLength`).
pub async fn read_frame<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Vec<u8>, SessionError> {
    let mut prefix = [0_u8; 4];
    stream.read_exact(&mut prefix).await?;
    read_frame_body(stream, prefix).await
}

/// `read_frame` for a frame whose first length-prefix byte was already read.
pub(super) async fn read_frame_after<S: AsyncRead + Unpin>(
    stream: &mut S,
    first: u8,
) -> Result<Vec<u8>, SessionError> {
    let mut prefix = [first, 0, 0, 0];
    stream.read_exact(&mut prefix[1..]).await?;
    read_frame_body(stream, prefix).await
}

pub(super) async fn read_frame_body<S: AsyncRead + Unpin>(
    stream: &mut S,
    prefix: [u8; 4],
) -> Result<Vec<u8>, SessionError> {
    let length = FrameLength::from_prefix(&prefix)?;
    let mut body = vec![0_u8; length.get() as usize];
    stream.read_exact(&mut body).await?;
    let _capture_unavailable = QUALIFICATION_TRANSCRIPT.try_with(|capture| {
        let mut capture = capture.borrow_mut();
        if let Some(bytes) = capture.as_mut() {
            if bytes.len() + prefix.len() + body.len() > QUALIFICATION_TRANSCRIPT_LIMIT {
                *capture = None;
            } else {
                bytes.extend_from_slice(&prefix);
                bytes.extend_from_slice(&body);
            }
        }
    });
    Ok(body)
}

/// The server sends `ACCEPTED` for every typed disposition except `REJECTED`, which it sends
/// with `REJECTED` (`connection.rs` `serve_admitted`, both `STEP` and `USE_INTENT`); any other
/// pairing is a violation.
/// A server that sends a capability 11 disposition (11 to 17) or a gate message id to a session
/// that did not select capability 11 broke the negotiation: the result fails closed. So does a
/// capability 22 disposition (18 or 19) to a session that did not select capability 22.
pub(super) fn check_use_result_negotiated(
    disposition: UseDisposition,
    gate_message_id: Option<u8>,
    world_interaction_selected: bool,
    rune_use_selected: bool,
) -> Result<(), SessionError> {
    if ((disposition.needs_world_interaction() || gate_message_id.is_some())
        && !world_interaction_selected)
        || (disposition.needs_rune_use() && !rune_use_selected)
    {
        return Err(SessionError::WorldObject(
            world_object::WorldObjectError::Malformed,
        ));
    }
    Ok(())
}

pub(super) fn check_status_pairing(
    command_id: u64,
    status: CommandStatus,
    disposition_rejected: bool,
) -> Result<(), SessionError> {
    let consistent = match status {
        CommandStatus::Accepted => !disposition_rejected,
        CommandStatus::Rejected => disposition_rejected,
        CommandStatus::DuplicateReplay | CommandStatus::DuplicateOutcomeExpired => false,
    };
    if consistent {
        Ok(())
    } else {
        Err(SessionError::InconsistentCommandResult { command_id, status })
    }
}
