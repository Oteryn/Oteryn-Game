use super::*;
use crate::gameplay_transport::format_connection_trace;
use oteryn_error_codes::{FieldValue, Level, Line};
use crate::gameplay_transport::item_view::ItemViewSnapshotDomain;
use crate::gameplay_transport::spell_cooldowns as owner;
use oteryn_protocol_oteryn::presentation as wire;
pub(super) use owner::CooldownFeed;

pub(super) async fn snapshot<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    feed: Option<&mut CooldownFeed>,
    rows: &mut [ItemViewSnapshotDomain],
) -> Result<(), ServeEnd> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_PRESENTATION_V1)
    {
        return Ok(());
    }
    // Decision A: the native-House recovery decision this waits on keeps its
    // transport-decision bound (as in vitals) before the socket fence starts.
    let deadlines = crate::gameplay_transport::connection::join_leaf_wait(
        crate::durability::ROOT_RECOVERY_WINDOW,
        feed.ok_or(ServeEnd::Disconnected)?.take_snapshot(),
    )
    .await
    .flatten()
    .ok_or(ServeEnd::Disconnected)?;
    let row = rows
        .iter_mut()
        .find(|row| row.domain_id == wire::STATE_DOMAIN_ACTOR_COOLDOWNS)
        .ok_or_else(|| command::disconnected("cooldowns.snapshot.domain", "none"))?;
    row.revision = admitted.continuity.cooldown_revision;
    row.payload =
        owner::payload(&deadlines, authority.cooldown_clock_us(), true, None).map_err(|error| {
            command::disconnected(
                "cooldowns.snapshot.encode_payload",
                format_args!("{error:?}"),
            )
        })?;
    Ok(())
}

pub(super) fn frames<A: FreshAdmissionAuthority>(
    authority: &A,
    feed: Option<&CooldownFeed>,
    next: &mut SessionContinuity,
    cast_revision: Option<u64>,
) -> Result<Vec<Vec<u8>>, ServeEnd> {
    let generation = next.connection_generation;
    let Some(feed) = feed else { return Ok(Vec::new()); };
    let Some(committed) = feed.take(generation, cast_revision) else {
        return Ok(Vec::new());
    };
    let rescued = committed
        .rescued
        .filter(|(revision, _)| next.vitals_revision != 0 && *revision > next.vitals_revision);
    let mut frames = Vec::new();
    if let Some(deadlines) = committed.deadlines {
        let sparse = next
            .selected_capabilities
            .contains(wire::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1);
        let delta_type = if sparse && rescued.is_some() {
            wire::DELTA_TYPE_ACTOR_COOLDOWNS_WITH_VITALS_V1
        } else if sparse {
            wire::DELTA_TYPE_ACTOR_COOLDOWNS_SPARSE_V1
        } else {
            wire::DELTA_TYPE_ACTOR_COOLDOWNS_V1
        };
        let revision = next
            .cooldown_revision
            .checked_add(1)
            .ok_or_else(|| command::disconnected("cooldowns.frames.revision", "none"))?;
        let sequence = next
            .server_sequence
            .checked_add(1)
            .ok_or_else(|| command::disconnected("cooldowns.frames.sequence", "none"))?;
        let now_us = authority.cooldown_clock_us();
        #[cfg(test)]
        let now_us = owner::TEST_PUBLICATION_DELAY_US
            .try_with(|delay| {
                now_us.saturating_add(delay.load(std::sync::atomic::Ordering::Relaxed))
            })
            .unwrap_or(now_us);
        let payload = owner::payload(&deadlines, now_us, !sparse, Some(&committed.started))
            .map_err(|error| {
                command::disconnected("cooldowns.frames.encode_payload", format_args!("{error:?}"))
            })?;
        frames.push(
            encode_state_delta(
                generation,
                sequence,
                wire::STATE_DOMAIN_ACTOR_COOLDOWNS,
                next.cooldown_revision,
                revision,
                delta_type,
                &payload,
            )
            .map_err(|error| {
                command::disconnected("cooldowns.frames.encode_delta", format_args!("{error:?}"))
            })?,
        );
        next.server_sequence = sequence;
        next.cooldown_revision = revision;
        if !committed.commits.is_empty() {
            let session = format_connection_trace(*feed.game_session_id.as_bytes());
            let trace = crate::gameplay_transport::connection::diagnostic_connection_trace()
                .map(format_connection_trace);
            for ((kind, id), commit) in committed.commits {
                let Some(&deadline) = deadlines.get(&(kind, id)) else {
                    continue;
                };
                let field = match kind {
                    wire::ActorCooldownKind::Spell => "spell_deadline_us",
                    wire::ActorCooldownKind::Group => "group_deadline_us",
                };
                let mut line = Line::new(Level::Info, "gameplay_transport", "cooldown_publication")
                    .field("session", FieldValue::Token(&session))
                    .field("generation", FieldValue::U64(generation))
                    .field("command_id", FieldValue::U64(commit.command_id))
                    .field("commit_clock_us", FieldValue::U64(commit.clock_us))
                    .field(
                        "publication_clock_us",
                        FieldValue::U64(now_us),
                    )
                    .field("cooldown_id", FieldValue::U64(u64::from(id)))
                    .field(field, FieldValue::U64(deadline));
                if let Some(trace) = trace.as_deref() {
                    line = line.trace(trace);
                }
                oteryn_error_codes::emit("oteryn-game-server", &line);
            }
        }
    }
    if let Some((revision, value)) = rescued {
        let (sequence, frame) = vitals_delta(
            generation,
            next.server_sequence,
            next.vitals_revision,
            revision,
            &value,
            next.selected_capabilities
                .contains(oteryn_protocol_oteryn::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1),
        )
        .ok_or_else(|| command::disconnected("cooldowns.frames.rescue_vitals", "none"))?;
        next.server_sequence = sequence;
        next.vitals_revision = revision;
        frames.push(frame);
    }
    Ok(frames)
}

pub(super) async fn write_batch<S: AsyncWrite + Unpin>(
    stream: &mut S,
    frames: &[Vec<u8>],
    result: Option<&[u8]>,
) -> Result<(), ServeEnd> {
    if frames.is_empty() {
        if let Some(frame) = result {
            write_frame(stream, frame).await.map_err(|error| {
                command::disconnected(
                    "cooldowns.write_batch.write_frame",
                    format_args!("{:?}", error.kind()),
                )
            })?;
        }
        return Ok(());
    }
    let mut bytes = Vec::new();
    for frame in frames.iter().map(Vec::as_slice).chain(result) {
        let length = u32::try_from(frame.len())
            .ok()
            .and_then(|length| crate::foundation::FrameLength::new(length).ok())
            .ok_or_else(|| command::disconnected("cooldowns.write_batch.frame_length", "none"))?;
        bytes.extend_from_slice(&length.to_prefix());
        bytes.extend_from_slice(frame);
    }
    tokio::time::timeout(IDLE_LIVENESS.interval, async {
        use tokio::io::AsyncWriteExt;
        #[cfg(test)]
        if crate::gameplay_transport::tcp_tls::FAIL_FRAME_WRITE
            .try_with(|fail| frames.iter().any(|frame| fail(frame)))
            .unwrap_or(false)
        {
            return Err((
                "cooldowns.write_batch.write_all",
                std::io::ErrorKind::BrokenPipe.into(),
            ));
        }
        #[cfg(test)]
        if crate::gameplay_transport::tcp_tls::STALL_FRAME_WRITE
            .try_with(|stall| frames.iter().any(|frame| stall(frame)))
            .unwrap_or(false)
        {
            std::future::pending::<()>().await;
        }
        stream
            .write_all(&bytes)
            .await
            .map_err(|error| ("cooldowns.write_batch.write_all", error))?;
        stream
            .flush()
            .await
            .map_err(|error| ("cooldowns.write_batch.flush", error))
    })
    .await
    .map_err(|_| {
        crate::gameplay_transport::tcp_tls::record_write_timeout();
        command::disconnected("cooldowns.write_batch.timeout", "Elapsed")
    })?
    .map_err(|(source, error)| {
        crate::gameplay_transport::tcp_tls::record_write_failure(&error);
        command::disconnected(source, format_args!("{:?}", error.kind()))
    })
}

pub(super) async fn refresh<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    let frames = frames(
        authority,
        session.cooldowns.as_ref(),
        &mut session.admitted.continuity,
        None,
    )?;
    session.sequence = session.admitted.continuity.server_sequence;
    write_batch(stream, &frames, None).await
}
