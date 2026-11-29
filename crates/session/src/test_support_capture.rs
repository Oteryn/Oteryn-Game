//! Qualification-only inbound capture and ordered vitals replay.
use super::*;
use oteryn_protocol_oteryn::actor_spell::{ActorVitals, STATE_DOMAIN_ACTOR_VITALS};
use std::cell::RefCell;
use std::future::Future;
use std::io::Cursor;

const MAX_CAPTURE_BYTES: usize = 64 * 1024 * 1024;

tokio::task_local! {
    static INBOUND: Option<RefCell<Vec<u8>>>;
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
        false,
        |_, _, _, _| Ok(()),
    )
    .await
}

/// Replays vitals through Session and exposes the decoded publication at each checkpoint.
pub async fn replay_vitals_with_events(
    bytes: &[u8],
    admission: Admission<'_>,
    game_session_id: GameSessionId,
    checkpoints: &[(u64, ActorVitals)],
    observe: impl FnMut(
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
        true,
        observe,
    )
    .await
}

async fn replay_vitals_inner(
    bytes: &[u8],
    admission: Admission<'_>,
    game_session_id: GameSessionId,
    checkpoints: &[(u64, ActorVitals)],
    require_relog: bool,
    mut observe: impl FnMut(
        u64,
        ActorVitals,
        Vec<SessionEvent>,
        Option<&[u8]>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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
    let stream = tokio::io::join(Cursor::new(recording), tokio::io::sink());
    let mut session = Session::admit(stream, admission).await?;
    let mut checkpoints = checkpoints.iter().peekable();
    session.take_events();
    let mut relog_start = None;
    while (session.stream.reader().position() as usize) < recording.len() {
        let offset = session.stream.reader().position() as usize;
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
            MessageType::CommandResult => session.next_sequence(&frame)?,
            MessageType::StateDelta => {
                let sequence = session.next_sequence(&frame)?;
                if decode_state_delta(frame.payload())?.domain_id == STATE_DOMAIN_ACTOR_VITALS {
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
                .map(|snapshot| snapshot.payload.as_slice());
            observe(sequence, *expected, events, spell_catalog)?;
            checkpoints.next();
        }
    }
    if checkpoints.next().is_some() {
        return Err("capture ended before all vitals checkpoints".into());
    }
    if require_relog {
        let offset = relog_start.ok_or("capture ended before fresh admission")?;
        let stream = tokio::io::join(Cursor::new(&recording[offset..]), tokio::io::sink());
        Session::admit(stream, admission).await?;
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
