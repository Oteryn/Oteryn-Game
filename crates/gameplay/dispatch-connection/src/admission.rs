use crate::{
    framing::{read_frame, write_frame_with_progress},
    join_recovery::{self, join_requires_recovery},
    trace::{connection_trace, enable_connection_trace},
};
use oteryn_gameplay_dispatch_core::{
    connection::{
        ADMITTED_GENERATION, AdmissionRefusal, AdmittedSession, ConnectionEnd,
        ConnectionIdentifiers, FreshAdmissionAttempt, LivenessPolicy, ResumeAttempt,
        SERVER_SCHEMA_REVISION,
    },
    connection_seam::{ConnectionAdmission, ConnectionTransport},
};
use oteryn_protocol_oteryn::{
    CommandStatus, FoundationProtocolError, MessageType, ServerResumeAcceptedValue,
    achievement_notices::CAPABILITY_ACHIEVEMENT_NOTICES_V1, decode_wire_envelope,
    encode_command_result, encode_protocol_error, encode_protocol_error_with_trace,
    encode_server_accepted, encode_server_accepted_with_trace, encode_server_resume_accepted,
};
use std::future::Future;
use tokio::io::{AsyncRead, AsyncWrite};

/// N8: the one pre-admission refusal frame is written and flushed within this bound, or dropped.
const ADMISSION_REFUSAL_WRITE_BOUND: std::time::Duration = std::time::Duration::from_secs(2);

#[allow(
    clippy::result_large_err,
    reason = "the terminal outcome carries the existing admitted connection for loss recovery"
)]
pub async fn admit_frame_by<S, A, I>(
    stream: &mut S,
    frame: &[u8],
    authority: &A,
    identifiers: &I,
    deadline: tokio::time::Instant,
) -> Result<AdmittedSession, ConnectionEnd>
where
    S: AsyncWrite + Unpin,
    A: ConnectionAdmission,
    I: ConnectionIdentifiers,
{
    // The listener nests this deadline scope inside connection tracing.
    let admission = Box::pin(admit_frame_inner(
        stream,
        frame,
        authority,
        identifiers,
        deadline,
    ));
    oteryn_gameplay_durability::durability::with_holder_deadline(deadline, admission).await
}

#[allow(
    clippy::result_large_err,
    reason = "the terminal outcome carries the existing admitted connection for loss recovery"
)]
pub async fn admit_frame_inner<S, A, I>(
    stream: &mut S,
    frame: &[u8],
    authority: &A,
    identifiers: &I,
    deadline: tokio::time::Instant,
) -> Result<AdmittedSession, ConnectionEnd>
where
    S: AsyncWrite + Unpin,
    A: ConnectionAdmission,
    I: ConnectionIdentifiers,
{
    A::Transport::refuse_observer_bootstrap(stream, frame).await?;
    let envelope = match decode_wire_envelope(frame) {
        Ok(envelope) => envelope,
        Err(error) => return Err(reject::<A::Transport, _>(stream, error, 0).await),
    };
    let bootstrap = match envelope.message_type() {
        MessageType::ClientBootstrap => envelope.client_bootstrap(),
        MessageType::ClientResume => {
            let resume = match envelope.client_resume() {
                Ok(resume) => resume,
                Err(error) => return Err(reject::<A::Transport, _>(stream, error, 0).await),
            };
            let Some(transport) = identifiers.transport_ref() else {
                return Err(ConnectionEnd::ResumeUnavailable);
            };
            let resumed = join_stage(
                Some(deadline),
                Box::pin(authority.resume(ResumeAttempt {
                    game_session_id: resume.game_session_id,
                    recovery_material: resume.reconnect_material,
                    transport,
                    last_applied_server_sequence: resume.last_applied_server_sequence,
                    supported_capabilities: resume.supported_capabilities,
                })),
            )
            .await
            .unwrap_or(Err(AdmissionRefusal::Unavailable));
            if resumed.is_err()
                && let Some(committed) = join_recovery::committed_join()
            {
                return Err(join_unavailable::<A::Transport, _>(stream, committed, 0).await);
            }
            let resumed = match resumed {
                Ok(resumed) => resumed,
                // ADMIT0 §4: the owner reached this only after authenticating the recovery
                // credential, so the typed refusal may be revealed. One frame, then close.
                Err(AdmissionRefusal::RecoveryCapabilityRequired) => {
                    let _ = tokio::time::timeout_at(
                        deadline.min(tokio::time::Instant::now() + ADMISSION_REFUSAL_WRITE_BOUND),
                        send_error::<A::Transport, _>(
                            stream,
                            FoundationProtocolError::RecoveryCapabilityRequired,
                            0,
                        ),
                    )
                    .await;
                    return Err(ConnectionEnd::AdmissionRefused(
                        AdmissionRefusal::RecoveryCapabilityRequired,
                    ));
                }
                // Every other refusal stays silent: nothing about the session is revealed.
                Err(refusal) => {
                    A::Transport::report_admission_refusal(refusal);
                    return Err(ConnectionEnd::ResumeUnavailable);
                }
            };
            if tokio::time::Instant::now() >= deadline {
                return Err(join_unavailable::<A::Transport, _>(stream, resumed, 0).await);
            }
            let continuity = resumed.continuity;
            // CAP-NEG-1: the resumed session keeps its original selection. The owning authority
            // refuses a resume that cannot keep it before committing; this never acknowledges one.
            if !continuity
                .selected_capabilities
                .resumable_with(resume.supported_capabilities)
            {
                return Err(ConnectionEnd::AdmittedThenDisconnected(resumed));
            }
            // A real activity receipt/current owner supplies the exact scope;
            // no House acknowledgement or unsolicited command result is used.
            let Ok(Ok(activity_scope)) =
                tokio::time::timeout_at(deadline, authority.activity_scope_snapshot(resumed)).await
            else {
                A::Transport::operator_event(&format!(
                    "event=resume_bootstrap_failed phase=activity_scope code={}",
                    FoundationProtocolError::SessionJoinUnavailable.code()
                ));
                return Err(join_unavailable::<A::Transport, _>(stream, resumed, 0).await);
            };
            let Ok(accepted) = encode_server_resume_accepted(&ServerResumeAcceptedValue {
                game_session_id: resumed.game_session_id,
                connection_generation: continuity.connection_generation,
                current_server_sequence: continuity.server_sequence,
                next_command_id: continuity.next_command_id,
                schema_revision: SERVER_SCHEMA_REVISION,
                selected_capabilities: continuity.selected_capabilities.as_slice(),
            }) else {
                return Err(join_unavailable::<A::Transport, _>(stream, resumed, 0).await);
            };
            write_join_frame::<A::Transport, _>(stream, &accepted, resumed, 0, deadline).await?;
            let generation = continuity.connection_generation;
            let Ok(Ok(house_ack)) =
                tokio::time::timeout_at(deadline, authority.house_scope_ack(resumed)).await
            else {
                return Err(join_unavailable::<A::Transport, _>(stream, resumed, generation).await);
            };
            if let Some((command, payload)) = house_ack {
                if command == 0 {
                    // The native owner admits zero only for an authenticated
                    // fresh House restoration. It is server provenance, not a
                    // client command: the House scope is published by the
                    // existing domain-51 join/resync snapshot instead.
                    return Ok(resumed);
                }
                let Some(Ok(ack)) = continuity.server_sequence.checked_add(1).map(|sequence| {
                    encode_command_result(
                        generation,
                        sequence,
                        command,
                        CommandStatus::Accepted,
                        &payload,
                    )
                }) else {
                    return Err(
                        join_unavailable::<A::Transport, _>(stream, resumed, generation).await,
                    );
                };
                write_join_frame::<A::Transport, _>(stream, &ack, resumed, generation, deadline)
                    .await?;
                let mut resumed = resumed;
                resumed.continuity.server_sequence += 1;
                return Ok(resumed);
            }
            if activity_scope.is_none()
                && (resumed.game_session_id != resume.game_session_id
                    || resumed.item_fence.is_some_and(|f| {
                        matches!(
                            f.runtime_scope,
                            oteryn_gameplay_entities::RuntimeScopeRefV1::Instance { .. }
                        )
                    }))
            {
                return Err(ConnectionEnd::AdmittedThenDisconnected(resumed));
            }
            return Ok(resumed);
        }
        _ => Err(FoundationProtocolError::MalformedEnvelope),
    };
    let bootstrap = match bootstrap {
        Ok(bootstrap) => bootstrap,
        Err(error) => return Err(reject::<A::Transport, _>(stream, error, 0).await),
    };
    let (Some(game_session_id), Some(transport)) =
        (identifiers.game_session_id(), identifiers.transport_ref())
    else {
        return Err(ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::Unavailable,
        ));
    };
    // CAP-NEG-1: the client's supported capabilities the server offers, with their `requires`.
    // WEATHER-1: capability 26 is offered only while the authority holds a weather source.
    let Some(Some(selected)) = join_stage(
        Some(deadline),
        authority.fresh_capability_selection(bootstrap.supported_capabilities),
    )
    .await
    else {
        return Err(ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::Unavailable,
        ));
    };
    join_recovery::retain_fresh_selection(selected);
    if selected.contains(oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1) {
        enable_connection_trace();
    }
    // ADMIT0 §4: no capability refusal precedes the owner's grant authentication; the owner
    // checks the Channel's required set itself and answers ADMISSION_CAPABILITY_REQUIRED.
    let attempt = FreshAdmissionAttempt {
        character_id: bootstrap.character_id,
        admission_material: bootstrap.admission_material,
        game_session_id,
        transport,
        supported_capabilities: bootstrap.supported_capabilities,
    };
    let outcome = join_stage(Some(deadline), Box::pin(authority.admit(attempt)))
        .await
        .unwrap_or(Err(AdmissionRefusal::Unavailable));
    let mut admitted = match outcome {
        Ok(admitted) => admitted,
        Err(refusal) => {
            if let Some(committed) = join_recovery::committed_join() {
                return Err(join_unavailable::<A::Transport, _>(stream, committed, 0).await);
            }
            A::Transport::report_admission_refusal(refusal);
            if let AdmissionRefusal::Classified(error) = refusal {
                // N8: exactly one ProtocolError at generation 0, then close. A slow or
                // failed peer write changes nothing: the refusal already stands.
                let _ = tokio::time::timeout_at(
                    deadline.min(tokio::time::Instant::now() + ADMISSION_REFUSAL_WRITE_BOUND),
                    send_error::<A::Transport, _>(stream, error, 0),
                )
                .await;
            }
            if let AdmissionRefusal::ChannelSwitch(status) = refusal
                && status.lock == oteryn_protocol_oteryn::channel_switch::SwitchLock::ChannelFull
            {
                let frame = oteryn_protocol_oteryn::admission_queue::encode_channel_full();
                let _ = tokio::time::timeout_at(
                    deadline.min(tokio::time::Instant::now() + ADMISSION_REFUSAL_WRITE_BOUND),
                    A::Transport::write_frame(stream, &frame),
                )
                .await;
            }
            if let AdmissionRefusal::Queued(queue) = refusal
                && let Ok(frame) =
                    oteryn_protocol_oteryn::admission_queue::encode_queue_refusal(queue)
            {
                let _ = tokio::time::timeout_at(
                    deadline.min(tokio::time::Instant::now() + ADMISSION_REFUSAL_WRITE_BOUND),
                    A::Transport::write_frame(stream, &frame),
                )
                .await;
            }
            return Err(ConnectionEnd::AdmissionRefused(refusal));
        }
    };
    if join_requires_recovery() || tokio::time::Instant::now() >= deadline {
        return Err(join_unavailable::<A::Transport, _>(stream, admitted, 0).await);
    }
    admitted.continuity.selected_capabilities = selected;
    // ACHIEVEMENT-0 §5: a session that selected capability 8 starts domain 13 at revision 0.
    admitted.continuity.achievement_notice_revision = selected
        .contains(CAPABILITY_ACHIEVEMENT_NOTICES_V1)
        .then_some(0);
    let accepted_value = oteryn_protocol_oteryn::ServerAcceptedValue {
        game_session_id: admitted.game_session_id,
        world_id: admitted.world_id,
        channel_id: admitted.channel_id,
        connection_generation: ADMITTED_GENERATION,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: SERVER_SCHEMA_REVISION,
        selected_capabilities: selected.as_slice(),
    };
    let Ok(accepted) = (match connection_trace().filter(|_| {
        selected.contains(oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1)
    }) {
        Some(trace) => encode_server_accepted_with_trace(&accepted_value, &trace),
        None => encode_server_accepted(&accepted_value),
    }) else {
        return Err(join_unavailable::<A::Transport, _>(stream, admitted, 0).await);
    };
    let accepted =
        if let Some(Some(document)) = join_optional_stage(authority.client_bulletin()).await {
            oteryn_protocol_oteryn::bulletin::append_to_acceptance(&accepted, &document)
                .unwrap_or(accepted)
        } else {
            accepted
        };
    write_join_frame::<A::Transport, _>(stream, &accepted, admitted, 0, deadline).await?;
    Ok(admitted)
}

/// No gameplay command, state or liveness semantics are allocated to the seam:
/// any post-admission input ends the connection without mutation.
pub async fn hold_admitted<T: ConnectionTransport, S>(
    stream: &mut S,
    admitted: AdmittedSession,
) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let frame = match read_frame(stream).await {
        Ok(frame) => frame,
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return close_admitted::<T, _>(
                stream,
                admitted,
                FoundationProtocolError::MalformedFrame,
            )
            .await;
        }
        Err(_) => return ConnectionEnd::AdmittedThenDisconnected(admitted),
    };
    let error = match decode_wire_envelope(&frame) {
        Err(error) => error,
        Ok(envelope)
            if envelope.connection_generation() != admitted.continuity.connection_generation =>
        {
            FoundationProtocolError::StaleConnectionGeneration
        }
        Ok(_) => FoundationProtocolError::UnknownMessageType,
    };
    let _ = send_error::<T, _>(stream, error, admitted.continuity.connection_generation).await;
    ConnectionEnd::AdmittedThenClosed(admitted, error)
}

/// ARCH-PROGRESSION-SOURCE-0 §1.5: an admitted session that is not playable but holds a runtime
/// actor is held at most `policy.interval * policy.missed_limit`; then the connection reports
/// `NOT_SUPPORTED` before closing, so a silent client cannot keep its committed GameSession and slot. A frame
/// before the bound ends it as `hold_admitted` does. A session with no actor is held unbounded.
pub async fn hold_refused<T: ConnectionTransport, S>(
    stream: &mut S,
    admitted: AdmittedSession,
    policy: LivenessPolicy,
) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if admitted.runtime_actor.is_none() {
        return hold_admitted::<T, _>(stream, admitted).await;
    }
    let bound = policy.interval.saturating_mul(policy.missed_limit);
    match tokio::time::timeout(bound, hold_admitted::<T, _>(stream, admitted)).await {
        Ok(end) => end,
        Err(_) => {
            close_admitted::<T, _>(stream, admitted, FoundationProtocolError::NotSupported).await
        }
    }
}

pub async fn close_admitted<T: ConnectionTransport, S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    error: FoundationProtocolError,
) -> ConnectionEnd {
    let _ = send_error::<T, _>(stream, error, admitted.continuity.connection_generation).await;
    ConnectionEnd::AdmittedThenClosed(admitted, error)
}

#[allow(
    clippy::result_large_err,
    reason = "the terminal outcome carries the existing admitted connection for loss recovery"
)]
async fn write_join_frame<T: ConnectionTransport, S: AsyncWrite + Unpin>(
    stream: &mut S,
    frame: &[u8],
    admitted: AdmittedSession,
    generation: u64,
    deadline: tokio::time::Instant,
) -> Result<(), ConnectionEnd> {
    if tokio::time::Instant::now() >= deadline {
        return Err(join_unavailable::<T, _>(stream, admitted, generation).await);
    }
    let mut started = false;
    match tokio::time::timeout_at(
        deadline,
        write_frame_with_progress(stream, frame, &mut started),
    )
    .await
    {
        Ok(Ok(())) => Ok(()),
        Err(_) if !started => Err(join_unavailable::<T, _>(stream, admitted, generation).await),
        Ok(Err(_)) | Err(_) => Err(ConnectionEnd::AdmittedThenDisconnected(admitted)),
    }
}

/// Reserve the greater part of the remaining shared budget for required
/// admission work. A ready optional observation still gets an immediate poll.
pub async fn join_optional_stage<T>(stage: impl Future<Output = T>) -> Option<T> {
    let Some(deadline) = oteryn_gameplay_durability::durability::holder_deadline() else {
        return Some(stage.await);
    };
    let now = tokio::time::Instant::now();
    let allowance =
        (deadline.saturating_duration_since(now) / 8).min(std::time::Duration::from_millis(200));
    join_stage(Some(now + allowance), stage).await
}

pub async fn join_stage<T>(
    deadline: Option<tokio::time::Instant>,
    stage: impl Future<Output = T>,
) -> Option<T> {
    if let Some(deadline) = deadline {
        if tokio::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::timeout_at(
            deadline,
            oteryn_gameplay_durability::durability::with_holder_deadline(deadline, stage),
        )
        .await
        .ok()
    } else {
        Some(stage.await)
    }
}

/// FND-04C §4.1 (owner 2026-11-10): an admitted or resumed session whose join could not be
/// prepared or sent reports `SESSION_JOIN_UNAVAILABLE` once before the transport closes, at
/// `generation` (0 before the client was told it was admitted). A slow or failed write changes
/// nothing: the end stays the same.
pub async fn send_join_unavailable<T: ConnectionTransport, S: AsyncWrite + Unpin>(
    stream: &mut S,
    generation: u64,
) {
    let ordinary = tokio::time::Instant::now() + ADMISSION_REFUSAL_WRITE_BOUND;
    let deadline = join_recovery::join_deadline()
        .or_else(oteryn_gameplay_durability::durability::holder_deadline)
        .map_or(ordinary, |deadline| ordinary.min(deadline));
    let _ = tokio::time::timeout_at(
        deadline,
        send_error::<T, _>(
            stream,
            FoundationProtocolError::SessionJoinUnavailable,
            generation,
        ),
    )
    .await;
}

/// `AdmittedThenDisconnected` after [`send_join_unavailable`].
pub fn join_unavailable<T: ConnectionTransport, S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    generation: u64,
) -> std::pin::Pin<Box<impl Future<Output = ConnectionEnd>>> {
    Box::pin(async move {
        send_join_unavailable::<T, _>(stream, generation).await;
        ConnectionEnd::AdmittedThenDisconnected(admitted)
    })
}

async fn reject<T: ConnectionTransport, S: AsyncWrite + Unpin>(
    stream: &mut S,
    error: FoundationProtocolError,
    generation: u64,
) -> ConnectionEnd {
    let _ = send_error::<T, _>(stream, error, generation).await;
    ConnectionEnd::ProtocolViolation(error)
}

pub async fn send_error<T: ConnectionTransport, S: AsyncWrite + Unpin>(
    stream: &mut S,
    error: FoundationProtocolError,
    generation: u64,
) -> std::io::Result<()> {
    let frame = match connection_trace() {
        Some(trace) => encode_protocol_error_with_trace(error, generation, &trace),
        None => encode_protocol_error(error, generation),
    }
    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    T::write_frame(stream, &frame).await
}

#[cfg(test)]
mod tests;
