use super::{AdmissionRefusal, AdmittedSession, FreshAdmissionAuthority, ResumeAttempt};
use crate::foundation::decode_wire_envelope;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::recovery::{ServerResumePrepared, encode_resume_prepared};
use std::cell::RefCell;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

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
        .map_err(|_| AdmissionRefusal::Rejected)?
        .map_err(|_| AdmissionRefusal::Rejected)
}

pub(super) async fn resume(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    attempt: ResumeAttempt<'_>,
    deadline: Instant,
) -> (Result<AdmittedSession, AdmissionRefusal>, Option<Vec<u8>>) {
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
        timeout_at(
            candidate.deadline.min(deadline),
            confirm_on_candidate(stream, &attempt, &candidate, commit),
        )
        .await
        .ok()??;
        Some(candidate.material)
    };
    tokio::join!(owner, client)
}

async fn confirm_on_candidate(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    attempt: &ResumeAttempt<'_>,
    candidate: &Prepared,
    commit: oneshot::Sender<()>,
) -> Option<()> {
    let frame = encode_resume_prepared(&ServerResumePrepared {
        game_session_id: attempt.game_session_id,
        reconnect_attempt_ref: candidate.attempt_ref,
        candidate_generation: candidate.generation,
        reconnect_material: &candidate.material,
    })
    .ok()?;
    for _ in 0..3 {
        write_frame(stream, &frame).await.ok()?;
        let input = read_frame(stream).await.ok()?;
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
            return commit.send(()).ok();
        }
        if resume.reconnect_material != attempt.recovery_material {
            return None;
        }
    }
    None
}
