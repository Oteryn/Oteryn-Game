//! Qualification-only inbound capture and ordered vitals replay.
use super::*;
use oteryn_protocol_oteryn::actor_spell::{ActorVitals, STATE_DOMAIN_ACTOR_VITALS};
use std::cell::RefCell;
use std::future::Future;
use std::io::Cursor;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::ReadBuf;

const MAX_CAPTURE_BYTES: usize = 64 * 1024 * 1024;

tokio::task_local! {
    static INBOUND: Option<RefCell<Vec<u8>>>;
    static OUTBOUND: RefCell<Vec<u8>>;
}

/// Record exactly the length prefixes and inbound frame bodies consumed by this future.
pub async fn capture_inbound<T>(future: impl Future<Output = T>) -> (T, Vec<u8>) {
    let (output, bytes) = INBOUND
        .scope(Some(RefCell::new(Vec::new())), async {
            let output = future.await;
            (
                output,
                INBOUND.with(|bytes| bytes.as_ref().map_or_else(Vec::new, RefCell::take)),
            )
        })
        .await;
    // A nested observation also belongs to the enclosing wire recording.
    let _ = INBOUND.try_with(|parent| {
        if let Some(parent) = parent {
            parent.borrow_mut().extend_from_slice(&bytes);
        }
    });
    (output, bytes)
}

/// Record only the original writes performed by this future. Scope this around
/// the action under test so admission credentials cannot enter the capture.
pub async fn capture_outbound<T>(future: impl Future<Output = T>) -> (T, Vec<u8>) {
    OUTBOUND
        .scope(RefCell::new(Vec::new()), async {
            let output = future.await;
            (output, OUTBOUND.with(RefCell::take))
        })
        .await
}

pub(crate) fn record_outbound(prefix: &[u8; 4], body: &[u8]) -> io::Result<()> {
    OUTBOUND
        .try_with(|bytes| {
            let mut bytes = bytes.borrow_mut();
            if bytes.len() + prefix.len() + body.len() > MAX_CAPTURE_BYTES {
                return Err(io::Error::other(
                    "qualification capture exceeded its byte limit",
                ));
            }
            bytes.extend_from_slice(prefix);
            bytes.extend_from_slice(body);
            Ok(())
        })
        .unwrap_or(Ok(()))
}

/// Keep reads of an existing recording out of the surrounding live capture.
pub async fn without_inbound_capture<T>(future: impl Future<Output = T>) -> T {
    INBOUND.scope(None, future).await
}

pub(crate) fn record(prefix: &[u8; 4], body: &[u8]) -> io::Result<()> {
    INBOUND
        .try_with(|bytes| {
            let Some(bytes) = bytes else {
                return Ok(());
            };
            let mut bytes = bytes.borrow_mut();
            if bytes.len() + prefix.len() + body.len() > MAX_CAPTURE_BYTES {
                return Err(io::Error::other(
                    "qualification capture exceeded its byte limit",
                ));
            }
            bytes.extend_from_slice(prefix);
            bytes.extend_from_slice(body);
            Ok(())
        })
        .unwrap_or(Ok(()))
}

/// Re-admit from the recorded join and replay the exact vitals envelopes in sequence.
type ReplayError = Box<dyn std::error::Error + Send + Sync>;
pub type CapturedVitalsSession<'a> = Session<CapturedVitalsStream<'a>>;

/// Preserve the live command/reply boundary while the shipped handler pumps liveness.
pub struct CapturedVitalsStream<'a> {
    inbound: Cursor<&'a [u8]>,
    outbound: Vec<u8>,
    release_after: usize,
}

impl AsyncRead for CapturedVitalsStream<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.outbound.len() < self.release_after {
            return Poll::Pending;
        }
        Pin::new(&mut self.inbound).poll_read(cx, buf)
    }
}

impl AsyncWrite for CapturedVitalsStream<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.outbound).poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Original command bytes and the last inbound sequence observed before writing them.
pub struct CapturedCast<'a> {
    pub after_sequence: u64,
    pub wire: &'a [u8],
}

enum ReplayMode<'a> {
    Vitals,
    Relog,
    CastAndRelog(CapturedCast<'a>),
}

pub async fn replay_vitals(
    bytes: &[u8],
    admission: Admission<'_>,
    game_session_id: GameSessionId,
    checkpoints: &[(u64, ActorVitals)],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    replay_vitals_inner(
        bytes,
        admission,
        game_session_id,
        checkpoints,
        ReplayMode::Vitals,
        async |_, _| Ok(()),
        |_, _, _, _, _| Ok(()),
    )
    .await
}

/// Replays vitals through Session and exposes the decoded publication at each checkpoint.
pub async fn replay_vitals_with_events(
    bytes: &[u8],
    admission: Admission<'_>,
    game_session_id: GameSessionId,
    checkpoints: &[(u64, ActorVitals)],
    mut observe: impl FnMut(
        u64,
        ActorVitals,
        Vec<SessionEvent>,
        Option<&[u8]>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    replay_vitals_inner(
        bytes,
        admission,
        game_session_id,
        checkpoints,
        ReplayMode::Relog,
        async |_, _| Ok(()),
        |_, seq, vitals, events, catalog| observe(seq, vitals, events, catalog),
    )
    .await
}

/// Replay a shipped UI action against its original reply and verify every byte
/// it sends at the captured boundary.
pub async fn replay_vitals_with_cast(
    bytes: &[u8],
    admission: Admission<'_>,
    game_session_id: GameSessionId,
    checkpoints: &[(u64, ActorVitals)],
    captured: CapturedCast<'_>,
    cast: impl AsyncFnOnce(&mut CapturedVitalsSession<'_>, &[u8]) -> Result<(), ReplayError>,
    observe: impl FnMut(
        &mut CapturedVitalsSession<'_>,
        u64,
        ActorVitals,
        Vec<SessionEvent>,
        Option<&[u8]>,
    ) -> Result<(), ReplayError>,
) -> Result<(), ReplayError> {
    if captured.after_sequence == 0 || captured.wire.is_empty() {
        return Err("C08 replay requires the captured cast and its exact boundary".into());
    }
    replay_vitals_inner(
        bytes,
        admission,
        game_session_id,
        checkpoints,
        ReplayMode::CastAndRelog(captured),
        cast,
        observe,
    )
    .await
}

async fn replay_vitals_inner(
    bytes: &[u8],
    admission: Admission<'_>,
    game_session_id: GameSessionId,
    checkpoints: &[(u64, ActorVitals)],
    mode: ReplayMode<'_>,
    cast: impl AsyncFnOnce(&mut CapturedVitalsSession<'_>, &[u8]) -> Result<(), ReplayError>,
    mut observe: impl FnMut(
        &mut CapturedVitalsSession<'_>,
        u64,
        ActorVitals,
        Vec<SessionEvent>,
        Option<&[u8]>,
    ) -> Result<(), ReplayError>,
) -> Result<(), ReplayError> {
    if bytes.len() > MAX_CAPTURE_BYTES {
        return Err("oversize capture".into());
    }
    let mut wire = Cursor::new(bytes);
    let mut start = None;
    let mut join_end = None;
    while (wire.position() as usize) < bytes.len() {
        let offset = wire.position() as usize;
        let body = read_frame(&mut wire).await?;
        let frame = decode_wire_envelope(&body)?;
        if frame.message_type() == MessageType::ServerAccepted {
            let accepted = decode_server_accepted(frame.payload())?;
            start = (accepted.game_session_id == game_session_id).then_some(offset);
            join_end = None;
        } else if start.is_some() && frame.message_type() == MessageType::SnapshotCommit {
            join_end = Some(wire.position() as usize);
            break;
        }
    }
    let start = start.ok_or("capture missing the matching session admission")?;
    let _ = join_end.ok_or("capture missing the matching session snapshot")?;
    let recording = &bytes[start..];
    let stream = CapturedVitalsStream {
        inbound: Cursor::new(recording),
        outbound: Vec::new(),
        release_after: 0,
    };
    let mut session = Session::admit(stream, admission).await?;
    let mut checkpoints = checkpoints.iter().peekable();
    session.take_events();
    let mut relog_start = None;
    let mut cast = Some(cast);
    let require_relog = !matches!(mode, ReplayMode::Vitals);
    let mut cast_capture = match mode {
        ReplayMode::CastAndRelog(captured) => Some(captured),
        ReplayMode::Vitals | ReplayMode::Relog => None,
    };
    let verify_spatial_state = cast_capture.is_some();
    while (session.stream.inbound.position() as usize) < recording.len() {
        if let Some(captured) = &cast_capture
            && session.last_server_sequence() == captured.after_sequence
        {
            let reply_start = session.stream.inbound.position() as usize;
            let mut captured_command = captured.wire;
            let command_frame = read_frame(&mut captured_command).await?;
            let command = decode_wire_envelope(&command_frame)?
                .client_command(session.connection_generation)?;
            if !captured_command.is_empty() {
                return Err("C08 captured spell control must contain exactly one command".into());
            }
            let original_wire_start = session.stream.outbound.len();
            session.stream.release_after = original_wire_start
                .checked_add(captured.wire.len())
                .ok_or("C08 captured command size overflow")?;
            let catalog = session
                .gated_snapshot(
                    oteryn_protocol_oteryn::actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG,
                )
                .ok_or("C08 replay cast requires a captured spell catalog")?
                .payload
                .clone();
            cast.take().ok_or("C08 replay attempted a second cast")?(&mut session, &catalog)
                .await?;
            if session.stream.outbound.get(original_wire_start..) != Some(captured.wire) {
                return Err("C08 physical spell control emitted different command bytes".into());
            }
            let mut exchange = &recording[reply_start..session.stream.inbound.position() as usize];
            let mut accepted = 0;
            while !exchange.is_empty() {
                let body = read_frame(&mut exchange).await?;
                let frame = decode_wire_envelope(&body)?;
                if frame.message_type() == MessageType::CommandResult {
                    let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
                    if result.command_id != command.command_id
                        || result.status != CommandStatus::Accepted
                    {
                        return Err(
                            "C08 native cast received a mismatched or unaccepted reply".into()
                        );
                    }
                    accepted += 1;
                }
            }
            if accepted != 1 {
                return Err("C08 native cast requires exactly one accepted wire reply".into());
            }
            cast_capture = None;
            let cast_end = session.last_server_sequence();
            let mut events = session.take_events();
            while let Some((sequence, expected)) = checkpoints.peek() {
                if *sequence > cast_end {
                    break;
                }
                // The exchange queues any vitals pushed before the cast result.
                // The claimed cast publication is the final applied sequence.
                let actual = if *sequence == cast_end {
                    session.actor_vitals()
                } else {
                    events.iter().find_map(|event| match event {
                        SessionEvent::ActorVitals(delta) if delta.server_sequence == *sequence => {
                            Some(&delta.value)
                        }
                        _ => None,
                    })
                };
                if actual != Some(expected) {
                    return Err(format!(
                        "C08 cast exchange vitals disagreed at server sequence {sequence}"
                    )
                    .into());
                }
                let delivered = if *sequence == cast_end {
                    std::mem::take(&mut events)
                } else {
                    Vec::new()
                };
                observe(&mut session, *sequence, *expected, delivered, None)?;
                checkpoints.next();
            }
        }
        let offset = session.stream.inbound.position() as usize;
        let body = read_frame(&mut session.stream).await?;
        let frame = decode_wire_envelope(&body)?;
        if frame.message_type() == MessageType::ServerAccepted && checkpoints.peek().is_none() {
            frame.validate(Direction::ServerToClient, false)?;
            if decode_server_accepted(frame.payload())?.game_session_id == game_session_id {
                return Err("replay captured the same session for the fresh admission".into());
            }
            relog_start = Some(offset);
            break;
        }
        frame.validate(Direction::ServerToClient, true)?;
        session.check_generation(&frame)?;
        let sequence = match frame.message_type() {
            MessageType::LivenessProbe => continue,
            MessageType::SnapshotBegin => {
                session.replace_snapshot(frame.payload()).await?;
                session.last_server_sequence()
            }
            MessageType::CommandResult => {
                let sequence = session.next_sequence(&frame)?;
                if cast_capture.is_some() {
                    let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
                    if result.command_id != session.next_command_id() {
                        return Err(
                            "C08 replay command result is out of order before the cast".into()
                        );
                    }
                    session.next_command_id = result
                        .command_id
                        .checked_add(1)
                        .ok_or("C08 replay command ID overflow")?;
                }
                sequence
            }
            MessageType::StateDelta => {
                let sequence = session.next_sequence(&frame)?;
                if verify_spatial_state
                    || decode_state_delta(frame.payload())?.domain_id == STATE_DOMAIN_ACTOR_VITALS
                {
                    let event = session.apply_state_delta(sequence, frame.payload())?;
                    session.queue_event(event)?;
                }
                sequence
            }
            other => return Err(format!("unexpected {other:?} during vitals replay").into()),
        };
        let events = session.take_events();
        if let Some((expected_sequence, expected)) = checkpoints.peek()
            && sequence >= *expected_sequence
        {
            if sequence != *expected_sequence || session.actor_vitals() != Some(expected) {
                return Err(format!(
                    "vitals replay disagreed at server sequence {expected_sequence}"
                )
                .into());
            }
            let spell_catalog = session
                .gated_snapshot(
                    oteryn_protocol_oteryn::actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG,
                )
                .map(|snapshot| snapshot.payload.clone());
            observe(
                &mut session,
                sequence,
                *expected,
                events,
                spell_catalog.as_deref(),
            )?;
            checkpoints.next();
        }
    }
    if cast_capture.is_some() {
        return Err("C08 replay ended before driving the spell control".into());
    }
    if checkpoints.next().is_some() {
        return Err("capture ended before all vitals checkpoints".into());
    }
    if require_relog {
        let offset = relog_start.ok_or("capture ended before fresh admission")?;
        let stream = tokio::io::join(Cursor::new(&recording[offset..]), tokio::io::sink());
        let fresh = Session::admit(stream, admission).await?;
        if verify_spatial_state
            && fresh.world_spatial().actor_position != session.world_spatial().actor_position
        {
            return Err("C08 replay fresh snapshot changed the saved position".into());
        }
    }
    Ok(())
}

/// After an accepted logout, require that the peer closes without sending more bytes.
pub async fn require_logout_eof<S: SessionStream>(
    session: &mut Session<S>,
) -> Result<(), SessionError> {
    let mut byte = [0];
    let read = bounded(
        session.deadline,
        "logout transport close",
        tokio::io::AsyncReadExt::read(&mut session.stream, &mut byte),
    )
    .await?;
    if read != 0 {
        return Err(io::Error::other("unexpected data after accepted logout").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rereading_a_logout_tail_does_not_add_frames_to_the_live_capture() -> Result<(), SessionError>
    {
        let frame = [0, 0, 0, 1, 42];
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let (result, recording) = runtime.block_on(capture_inbound(async {
            let (reply, tail) = capture_inbound(read_frame(&mut Cursor::new(frame))).await;
            assert_eq!(reply?, [42]);
            assert_eq!(
                without_inbound_capture(read_frame(&mut Cursor::new(tail))).await?,
                [42]
            );
            Ok::<(), SessionError>(())
        }));
        result?;
        assert_eq!(recording, frame);
        Ok(())
    }
}
