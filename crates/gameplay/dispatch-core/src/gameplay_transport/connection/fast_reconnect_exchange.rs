//! Core part of `gameplay_transport::connection::fast_reconnect_exchange`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionRefusal;
use super::AdmittedSession;
use std::cell::RefCell;
use tokio::sync::oneshot;
use tokio::time::Instant;
use tokio::time::timeout_at;

pub struct AcceptanceReplay {
    pub digest: [u8; 32],
    pub controller: AdmittedSession,
    pub acceptance: Vec<u8>,
    pub deadline: Instant,
    pub remaining: u8,
}

pub struct Prepared {
    pub attempt_ref: u64,
    pub generation: u64,
    pub material: Vec<u8>,
    pub deadline: Instant,
}

pub struct TransportExchange {
    pub prepared: oneshot::Sender<Prepared>,
    pub commit: oneshot::Receiver<()>,
}

tokio::task_local! {
    pub static EXCHANGE: RefCell<Option<TransportExchange>>;
}

pub fn present() -> bool {
    EXCHANGE
        .try_with(|exchange| exchange.borrow().is_some())
        .unwrap_or(false)
}

/// Expose the inactive successor only after the durable PREPARE won. No
/// database transaction or runtime lock survives the transport exchange.
pub async fn prepare(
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
pub fn peer_deadline(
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

pub fn prepared_expired() -> AdmissionRefusal {
    AdmissionRefusal::Classified(
        crate::foundation::FoundationProtocolError::ReconnectPreparedExpired,
    )
}
