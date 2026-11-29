//! Qualification-only playback of the original server frames for one position cast.

use super::*;
use oteryn_client_runtime::combat::{CombatCommand, CombatReport, run_combat};
use oteryn_client_runtime::cursor_spell;
use oteryn_client_runtime::spell::SpellFeedback;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::actor_spell::{
    SpellCastDisposition, SpellCastIntent, SpellTargetPosition, decode_spell_cast_intent,
};
use oteryn_protocol_oteryn::presentation::{
    PresentationEvent, PresentationEventKind, PresentationSource,
};
use std::fs::OpenOptions;
use std::io::{Cursor, Write};
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

type ReplayError = Box<dyn StdError + Send + Sync>;
// Client appearance binding for CONST_ME_DEATH_ECHO.
const DEATH_ECHO_EFFECT_ID: u32 = 321;
const MAX_CAPTURE_BYTES: usize = 8 * 1024 * 1024;

struct IncomingCapture<S> {
    inner: S,
    bytes: Arc<Mutex<Option<Vec<u8>>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for IncomingCapture<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = output.filled().len();
        match Pin::new(&mut self.inner).poll_read(cx, output) {
            Poll::Ready(Ok(())) => {
                let mut bytes = self
                    .bytes
                    .lock()
                    .map_err(|_| io::Error::other("cast capture lock poisoned"))?;
                let Some(bytes) = bytes.as_mut() else {
                    return Poll::Ready(Ok(()));
                };
                let received = &output.filled()[start..];
                if received.len() > MAX_CAPTURE_BYTES - bytes.len() {
                    return Poll::Ready(Err(io::Error::other("cast capture bound exceeded")));
                }
                bytes.extend_from_slice(received);
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for IncomingCapture<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, input)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

struct Playback {
    bytes: Cursor<Vec<u8>>,
    writes: Arc<Mutex<Option<Vec<u8>>>>,
}

impl AsyncRead for Playback {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.bytes.position() == self.bytes.get_ref().len() as u64 {
            return Poll::Pending;
        }
        Pin::new(&mut self.bytes).poll_read(cx, output)
    }
}

impl AsyncWrite for Playback {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut captured = self
            .writes
            .lock()
            .map_err(|_| io::Error::other("cast replay lock poisoned"))?;
        if let Some(captured) = captured.as_mut() {
            if bytes.len() > MAX_CAPTURE_BYTES - captured.len() {
                return Poll::Ready(Err(io::Error::other("cast replay write bound exceeded")));
            }
            captured.extend_from_slice(bytes);
        }
        Poll::Ready(Ok(bytes.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Record one real cast and replay the original server frames through the native session.
/// The caller provides a newly allocated capture path. Outgoing admission credentials are never recorded.
pub async fn replay_live_position_cast(
    request: JoinRequest<'_>,
    spell: NonZeroU32,
    target: SpellTargetPosition,
    expected_vitals: ActorVitals,
    capture_path: &Path,
) -> Result<(CastOutcome, [u8; 16]), ReplayError> {
    let admission = || Admission {
        appearance_items: None,
        schema_revision: request.schema_revision,
        character_id: request.character_id,
        admission_material: request.admission_material,
        client_build_id: request.client_build_id,
        supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
        deadline: request.deadline,
    };
    let stream = oteryn_session_tcp::connect(TcpConnect {
        address: request.address,
        server_name: request.server_name,
        root_certificate: request.root_certificate,
        deadline: request.deadline,
    })
    .await?;
    let bytes = Arc::new(Mutex::new(Some(Vec::new())));
    let mut live = Session::admit(
        IncomingCapture {
            inner: stream,
            bytes: Arc::clone(&bytes),
        },
        admission(),
    )
    .await?;
    let position = live.world_spatial().actor_position;
    if position.x.checked_add(3) != Some(target.x)
        || position.y != target.y
        || position.floor != target.floor
        || live.actor_vitals() != Some(&expected_vitals)
    {
        return Err("C18b cast admission did not retain the prepared position and vitals".into());
    }
    let ready = live
        .actor_cooldown_snapshot()
        .ok_or("C18b cooldown snapshot absent")?;
    if ready
        .entries
        .iter()
        .any(|entry| entry.expires_at_ms > ready.server_now_ms)
    {
        return Err("C18b fixture has an active cooldown".into());
    }
    let session = live.join_snapshot().game_session_id;
    let CombatCommand::CastAt {
        spell: armed,
        position,
    } = select_and_click(spell, target)?
    else {
        return Err("C18b ground press did not produce an ordinary cursor cast".into());
    };
    let mut live_feedback = SpellFeedback::default();
    let result = cursor_spell::cast_at(&mut live, &mut live_feedback, armed, position).await?;
    if result.disposition != SpellCastDisposition::Cast {
        return Err(format!("C18b first position cast refused: {result:?}").into());
    }
    let vitals_sequence = result
        .actor_vitals_delta
        .as_ref()
        .ok_or("C18b cast omitted vitals")?
        .server_sequence;
    let impact = cursor_impact(
        &mut live,
        target,
        result.result_server_sequence,
        vitals_sequence,
    )
    .await?;
    let capture = {
        let capture = bytes
            .lock()
            .map_err(|_| "C18b capture lock poisoned")?
            .take()
            .ok_or("C18b capture already consumed")?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(capture_path)?.write_all(&capture)?;
        capture
    };
    let recorded = std::fs::read(capture_path)?;
    if recorded.is_empty() || recorded != capture {
        return Err("C18b capture differs from the bytes received in this session".into());
    }
    let writes = Arc::new(Mutex::new(None));
    let playback = Playback {
        bytes: Cursor::new(recorded),
        writes: Arc::clone(&writes),
    };
    let mut replay = Session::admit(playback, admission()).await?;
    if replay.join_snapshot().game_session_id != session
        || replay.actor_vitals() != Some(&expected_vitals)
    {
        return Err("C18b replay admission differs from the live cast session".into());
    }
    *writes.lock().map_err(|_| "C18b replay lock poisoned")? = Some(Vec::new());
    let mut feedback = SpellFeedback::default();
    let report = run_combat(&mut replay, &mut feedback, select_and_click(spell, target)?).await?;
    let replay_impact = cursor_impact(
        &mut replay,
        target,
        result.result_server_sequence,
        vitals_sequence,
    )
    .await?;
    if replay_impact != impact
        || report != CombatReport::Cast(SpellCastDisposition::Cast)
        || feedback.text() != Some("Spell cast")
        || live_feedback.text() != feedback.text()
        || replay.actor_vitals() != live.actor_vitals()
    {
        return Err("C18b native replay did not reproduce impact, feedback and vitals".into());
    }
    let mut emitted = Cursor::new(
        writes
            .lock()
            .map_err(|_| "C18b replay lock poisoned")?
            .take()
            .ok_or("C18b replay emitted no cast transcript")?,
    );
    let mut casts = 0;
    while emitted.position() < emitted.get_ref().len() as u64 {
        let frame = oteryn_session::read_frame(&mut emitted).await?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::ClientCommand {
            let command = envelope.client_command(envelope.connection_generation())?;
            let intent = decode_spell_cast_intent(command.payload)
                .map_err(|error| format!("C18b replay cursor intent decode: {error:?}"))?;
            if command.command_id != result.command_id
                || command.command_type != oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
                || envelope.client_command_session_id()?.is_some_and(|id| id != session.as_bytes())
                || intent
                    != (SpellCastIntent {
                        spell,
                        target: SpellTarget::Position(target),
                        aim_at_target: false,
                    })
            {
                return Err("C18b replay emitted a different cursor command".into());
            }
            casts += 1;
        }
    }
    if casts != 1 {
        return Err(format!("C18b replay emitted {casts} cursor commands").into());
    }
    let grace = tokio::time::Instant::now() + Duration::from_secs(60);
    while live
        .combat_state()
        .ok_or("C18b combat state absent")?
        .in_fight
    {
        let remaining = grace.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("C18b combat lock did not clear within 60 seconds".into());
        }
        live.service_liveness(remaining.min(Duration::from_millis(100)))
            .await?;
        for event in live.take_events() {
            check_after_echo(&event)?;
        }
    }
    if live.actor_vitals() != result.actor_vitals_delta.as_ref().map(|delta| &delta.value) {
        return Err("C18b cast vitals changed before logout".into());
    }
    let logout = live.logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("C18b asserted logout refused: {logout:?}").into());
    }
    for event in live.take_events() {
        check_after_echo(&event)?;
    }
    let duplicates = live.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(
            format!("C18b duplicate command outcomes through logout: {duplicates:?}").into(),
        );
    }
    live.drain_through_logout(logout).await?;
    Ok((result, *session.as_bytes()))
}

fn select_and_click(
    spell: NonZeroU32,
    target: SpellTargetPosition,
) -> Result<CombatCommand, ReplayError> {
    let mut selection = None;
    let arm = |selection: &mut Option<NonZeroU32>| -> Result<(), ReplayError> {
        for digit in spell.get().to_string().bytes() {
            let code = KeyCode::new(if digit == b'0' {
                39
            } else {
                u16::from(digit - b'1') + 30
            })?;
            let event = NormalizedInputEvent::Key {
                code,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Shift),
                repeat: false,
            };
            if !cursor_spell::select(selection, &event) {
                return Err("C18b native input did not arm the spell digit".into());
            }
        }
        Ok(())
    };
    arm(&mut selection)?;
    // The production shell delivers DeviceLost when focus blocks input.
    cursor_spell::select(&mut selection, &NormalizedInputEvent::DeviceLost);
    if cursor_spell::click(&mut selection, target).is_some() {
        return Err("C18b ordinary refocused click consumed a stale spell".into());
    }
    arm(&mut selection)?;
    let command = cursor_spell::click(&mut selection, target)
        .ok_or("C18b rearmed click did not produce a cast")?;
    if cursor_spell::click(&mut selection, target).is_some() {
        return Err("C18b cursor selection produced a second cast".into());
    }
    Ok(command)
}

fn check_cast_event(event: &SessionEvent, vitals_sequence: Option<u64>) -> Result<(), ReplayError> {
    match event {
        SessionEvent::ActorVitals(delta) if Some(delta.server_sequence) != vitals_sequence => {
            Err(format!("C18b unexpected vitals delta: {delta:?}").into())
        }
        SessionEvent::Inventory(_)
        | SessionEvent::ContainerViews(_)
        | SessionEvent::OpenContainer(_) => {
            Err(format!("C18b unexpected item change: {event:?}").into())
        }
        _ => Ok(()),
    }
}

fn check_after_echo(event: &SessionEvent) -> Result<(), ReplayError> {
    check_cast_event(event, None)?;
    match event {
        SessionEvent::InventoryCapacity(_) => Err("C18b unexpected late capacity update".into()),
        SessionEvent::Presentation(delta)
            if delta.value.iter().any(|event| {
                matches!(
                    event.kind,
                    PresentationEventKind::MagicEffect {
                        effect_id: DEATH_ECHO_EFFECT_ID,
                        source: PresentationSource::Own,
                        ..
                    }
                )
            }) =>
        {
            Err("C18b emitted an additional Death Echo after both impacts".into())
        }
        _ => Ok(()),
    }
}

async fn cursor_impact<S: oteryn_session::SessionStream>(
    session: &mut Session<S>,
    target: SpellTargetPosition,
    after: u64,
    vitals_sequence: u64,
) -> Result<Vec<(u64, PresentationEvent)>, ReplayError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut centers = Vec::new();
    let mut impacts = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("C18b did not publish both Death Echo impacts at the cursor".into());
        }
        for event in session.wait_for_events(remaining).await? {
            check_cast_event(&event, Some(vitals_sequence))?;
            if matches!(&event, SessionEvent::InventoryCapacity(delta) if delta.server_sequence > after)
            {
                return Err("C18b cast unexpectedly changed inventory capacity".into());
            }
            if let SessionEvent::Presentation(delta) = event
                && delta.server_sequence > after
            {
                let mut tiles = std::collections::BTreeSet::new();
                for event in delta.value {
                    let PresentationEventKind::MagicEffect {
                        position,
                        effect_id,
                        source: PresentationSource::Own,
                    } = event.kind
                    else {
                        continue;
                    };
                    if effect_id != DEATH_ECHO_EFFECT_ID {
                        return Err(format!("C18b unexpected own magic effect {effect_id}").into());
                    }
                    if position.floor != target.floor
                        || position.x.abs_diff(target.x) > 2
                        || position.y.abs_diff(target.y) > 2
                        || !tiles.insert((position.x, position.y))
                    {
                        return Err(format!(
                            "C18b unexpected or duplicate Death Echo tile {position:?}"
                        )
                        .into());
                    }
                    if position.x == target.x && position.y == target.y {
                        centers.push(delta.server_sequence);
                    }
                    impacts.push((delta.server_sequence, event));
                }
            }
        }
        if centers.len() == 2 {
            return Ok(impacts);
        }
        if centers.len() > 2 {
            return Err("C18b emitted more than two Death Echo centers".into());
        }
    }
}
