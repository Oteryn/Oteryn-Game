use super::{
    AdmissionRefusal, AdmittedSession, FoundationProtocolError, FreshAdmissionAuthority,
    ResumeAttempt,
};
use crate::foundation::decode_wire_envelope;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::recovery::{ServerResumePrepared, encode_resume_prepared};
use std::cell::RefCell;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

pub(super) struct Confirmation {
    pub(super) material: Vec<u8>,
    pub(super) digest: [u8; 32],
}

pub(super) struct AcceptanceReplay {
    digest: [u8; 32],
    controller: AdmittedSession,
    acceptance: Vec<u8>,
    deadline: Instant,
    remaining: u8,
}

pub(super) fn retain_acceptance(
    confirmation: Confirmation,
    controller: AdmittedSession,
    acceptance: Vec<u8>,
) {
    let _ = super::join_recovery::JOIN_RECOVERY.try_with(|state| {
        if let Ok(mut slot) = state.fast_acceptance.lock() {
            *slot = Some(AcceptanceReplay {
                digest: confirmation.digest,
                controller,
                acceptance,
                deadline: Instant::now() + std::time::Duration::from_secs(5),
                remaining: 2,
            });
        }
    });
}

/// The join scope belongs to the authenticated stream, and the exact echo is
/// matched by digest. An exhausted echo does not enter gameplay dispatch.
pub(super) fn replay_for(
    frame: &[u8],
    admitted: AdmittedSession,
) -> Option<Option<(Vec<u8>, Instant)>> {
    super::join_recovery::JOIN_RECOVERY
        .try_with(|state| {
            let mut slot = state.fast_acceptance.lock().ok()?;
            let replay = slot.as_mut()?;
            if Instant::now() >= replay.deadline
                || replay.controller.game_session_id != admitted.game_session_id
                || replay.controller.controller != admitted.controller
                || replay.controller.continuity.connection_generation
                    != admitted.continuity.connection_generation
            {
                *slot = None;
                return None;
            }
            if crate::gameplay_transport::game_reconnect_key::digest(frame) != replay.digest {
                return None;
            }
            if replay.remaining == 0 {
                return Some(None);
            }
            replay.remaining -= 1;
            Some(Some((replay.acceptance.clone(), replay.deadline)))
        })
        .ok()
        .flatten()
}

struct Prepared {
    attempt_ref: u64,
    generation: u64,
    material: Vec<u8>,
    deadline: Instant,
}

struct TransportExchange {
    prepared: oneshot::Sender<Prepared>,
    commit: oneshot::Receiver<()>,
}

tokio::task_local! {
    static EXCHANGE: RefCell<Option<TransportExchange>>;
}

pub(in crate::gameplay_transport) fn present() -> bool {
    EXCHANGE
        .try_with(|exchange| exchange.borrow().is_some())
        .unwrap_or(false)
}

/// Expose the inactive successor only after the durable PREPARE won. No
/// database transaction or runtime lock survives the transport exchange.
pub(in crate::gameplay_transport) async fn prepare(
    attempt_ref: u64,
    generation: u64,
    material: Vec<u8>,
    deadline: Instant,
) -> Result<(), AdmissionRefusal> {
    let exchange = EXCHANGE
        .try_with(|exchange| exchange.borrow_mut().take())
        .ok()
        .flatten()
        .ok_or(AdmissionRefusal::Rejected)?;
    exchange
        .prepared
        .send(Prepared {
            attempt_ref,
            generation,
            material,
            deadline,
        })
        .map_err(|_| AdmissionRefusal::Rejected)?;
    timeout_at(deadline, exchange.commit)
        .await
        .map_err(|_| prepared_expired())?
        .map_err(|_| {
            if Instant::now() >= deadline {
                prepared_expired()
            } else {
                AdmissionRefusal::Rejected
            }
        })
}

/// The database compares whole seconds inclusively. The peer can confirm
/// up to the start of the following second, subject to the overall budget.
pub(in crate::gameplay_transport) fn peer_deadline(
    sampled_at: Instant,
    now_ms: i64,
    inclusive_deadline: i64,
    join_deadline: Instant,
) -> Option<Instant> {
    let expires_ms = inclusive_deadline.checked_add(1)?.checked_mul(1000)?;
    let remaining = u64::try_from(expires_ms.checked_sub(now_ms)?).ok()?;
    (remaining > 0)
        .then(|| join_deadline.min(sampled_at + std::time::Duration::from_millis(remaining)))
}

pub(in crate::gameplay_transport) fn prepared_expired() -> AdmissionRefusal {
    AdmissionRefusal::Classified(
        crate::foundation::FoundationProtocolError::ReconnectPreparedExpired,
    )
}

#[derive(Default)]
pub(super) enum Progress {
    #[default]
    Waiting,
    WritingPrepared,
    Prepared,
    Confirmed,
}

impl Progress {
    pub(super) fn timed_out(&self) -> AdmissionRefusal {
        match self {
            Self::Prepared => prepared_expired(),
            Self::Waiting | Self::Confirmed => AdmissionRefusal::Classified(
                FoundationProtocolError::ReconnectReconciliationUnavailable,
            ),
            Self::WritingPrepared => AdmissionRefusal::Unavailable,
        }
    }
}

pub(super) async fn resume(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    attempt: ResumeAttempt<'_>,
    deadline: Instant,
    progress: &mut Progress,
) -> (
    Result<AdmittedSession, AdmissionRefusal>,
    Option<Confirmation>,
) {
    let (send_prepared, prepared) = oneshot::channel();
    let (commit, receive_commit) = oneshot::channel();
    let scope = RefCell::new(Some(TransportExchange {
        prepared: send_prepared,
        commit: receive_commit,
    }));
    let owner = EXCHANGE.scope(scope, async {
        let result = Box::pin(authority.resume(ResumeAttempt {
            game_session_id: attempt.game_session_id,
            recovery_material: attempt.recovery_material,
            transport: attempt.transport,
            last_applied_server_sequence: attempt.last_applied_server_sequence,
            supported_capabilities: attempt.supported_capabilities,
        }))
        .await;
        EXCHANGE.with(|exchange| drop(exchange.borrow_mut().take()));
        result
    });
    let client = async {
        let candidate = timeout_at(deadline, prepared).await.ok()?.ok()?;
        let digest = timeout_at(
            candidate.deadline.min(deadline),
            confirm_on_candidate(stream, &attempt, &candidate, commit, progress),
        )
        .await
        .ok()??;
        Some(Confirmation {
            material: candidate.material,
            digest,
        })
    };
    let (result, confirmation) = tokio::join!(owner, client);
    if matches!(progress, Progress::WritingPrepared) {
        return (Err(AdmissionRefusal::Unavailable), None);
    }
    (result, confirmation)
}

async fn confirm_on_candidate(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    attempt: &ResumeAttempt<'_>,
    candidate: &Prepared,
    mut commit: oneshot::Sender<()>,
    progress: &mut Progress,
) -> Option<[u8; 32]> {
    let frame = encode_resume_prepared(&ServerResumePrepared {
        game_session_id: attempt.game_session_id,
        reconnect_attempt_ref: candidate.attempt_ref,
        candidate_generation: candidate.generation,
        reconnect_material: &candidate.material,
    })
    .ok()?;
    for _ in 0..3 {
        *progress = Progress::WritingPrepared;
        write_frame(stream, &frame).await.ok()?;
        *progress = Progress::Prepared;
        let input = tokio::select! {
            () = commit.closed() => return None,
            input = read_frame(stream) => input.ok()?,
        };
        let envelope = decode_wire_envelope(&input).ok()?;
        envelope
            .validate(oteryn_protocol_oteryn::Direction::ClientToServer, false)
            .ok()?;
        let resume = envelope.client_resume().ok()?;
        if resume.game_session_id != attempt.game_session_id
            || resume.last_applied_server_sequence != attempt.last_applied_server_sequence
            || resume.supported_capabilities != attempt.supported_capabilities
        {
            return None;
        }
        if resume.reconnect_material == candidate.material {
            commit.send(()).ok()?;
            *progress = Progress::Confirmed;
            return Some(crate::gameplay_transport::game_reconnect_key::digest(
                &input,
            ));
        }
        if resume.reconnect_material != attempt.recovery_material {
            return None;
        }
    }
    None
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn last_valid_proof_second_allows_peer_confirmation() {
        let sampled = Instant::now();
        let join = sampled + std::time::Duration::from_secs(5);
        let expiry = 101;
        assert_eq!(
            peer_deadline(sampled, expiry * 1000 - 1, expiry - 1, join),
            Some(sampled + std::time::Duration::from_millis(1))
        );
        assert_eq!(
            peer_deadline(sampled, expiry * 1000, expiry - 1, join),
            None
        );
    }
}
