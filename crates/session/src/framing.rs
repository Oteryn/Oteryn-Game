//! Framing and exchange validation shared by session features.
use super::*;

/// A validated, correlated `CommandResult` with its typed payload still undecoded.
pub(super) struct ReceivedResult {
    pub(super) command_id: u64,
    pub(super) status: CommandStatus,
    pub(super) server_sequence: u64,
    pub(super) payload: Vec<u8>,
    pub(super) frame: Vec<u8>,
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

tokio::task_local! {
    static CLIENT_FRAME_TRACE: ();
    static QUALIFICATION_TRANSCRIPT: std::cell::RefCell<Option<Vec<u8>>>;
}

/// Enable outbound frame metadata for the calling qualification task. Frame bodies and
/// admission credentials are never emitted.
pub async fn trace_client_frames<T>(future: impl std::future::Future<Output = T>) -> T {
    CLIENT_FRAME_TRACE.scope((), future).await
}

/// Record a disposable qualification exchange on the calling task. The bootstrap records
/// only the character identity. All server frames and supported post-admission frames stay raw.
pub async fn capture_qualification_transcript<T>(
    future: impl std::future::Future<Output = T>,
) -> T {
    QUALIFICATION_TRANSCRIPT
        .scope(std::cell::RefCell::new(Some(Vec::new())), future)
        .await
}

pub fn take_qualification_transcript() -> Option<Vec<u8>> {
    QUALIFICATION_TRANSCRIPT
        .try_with(|capture| capture.borrow_mut().take())
        .ok()
        .flatten()
}

fn capture_qualification_frame(direction: u8, body: &[u8]) -> Result<(), SessionError> {
    QUALIFICATION_TRANSCRIPT
        .try_with(|capture| {
            let mut capture = capture.borrow_mut();
            let Some(bytes) = capture.as_mut() else {
                return Ok(());
            };
            if bytes.len() + 5 + body.len() > 64 * 1024 * 1024 {
                return Err(FoundationProtocolError::FrameTooLarge.into());
            }
            bytes.push(direction);
            bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
            bytes.extend_from_slice(body);
            Ok(())
        })
        .unwrap_or(Ok(()))
}

/// Writes one length-prefixed frame. Generic over the stream type (client or server side of any
/// transport) so a fake peer can frame with the exact same code the session uses.
pub async fn write_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    body: &[u8],
) -> Result<(), SessionError> {
    let length = FrameLength::new(
        u32::try_from(body.len()).map_err(|_error| FoundationProtocolError::FrameTooLarge)?,
    )?;
    stream.write_all(&length.to_prefix()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    if QUALIFICATION_TRANSCRIPT
        .try_with(|capture| capture.borrow().is_some())
        .unwrap_or(false)
    {
        let envelope = decode_wire_envelope(body)?;
        match envelope.message_type() {
            MessageType::ClientBootstrap => capture_qualification_frame(
                b'B',
                envelope.client_bootstrap()?.character_id.as_bytes(),
            )?,
            MessageType::LivenessAck => capture_qualification_frame(b'C', body)?,
            MessageType::ClientCommand => {
                let command = envelope.client_command(envelope.connection_generation())?;
                if !matches!(
                    command.command_type,
                    oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                        | oteryn_protocol_oteryn::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
                        | oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
                ) {
                    return Err(FoundationProtocolError::MalformedFrame.into());
                }
                capture_qualification_frame(b'C', body)?;
            }
            _ => return Err(FoundationProtocolError::MalformedFrame.into()),
        }
    }
    if CLIENT_FRAME_TRACE.try_with(|()| ()).is_ok()
        && let Ok(envelope) = decode_wire_envelope(body)
    {
        let generation = envelope.connection_generation();
        let command = envelope.client_command(generation).ok();
        eprintln!(
            "S15B_CLIENT_WIRE generation={generation} frame_type={:?} command_id={:?} command_type={:?} bytes={}",
            envelope.message_type(),
            command.as_ref().map(|value| value.command_id),
            command.as_ref().map(|value| value.command_type),
            body.len() + 4,
        );
    }
    Ok(())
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
    capture_qualification_frame(b'S', &body)?;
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
