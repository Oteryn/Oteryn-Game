use oteryn_gameplay_admission_evidence as admission_evidence;
use std::{fmt, io};
pub mod account_characters;
pub mod account_closure;
pub mod bazaar;
pub mod character_commands;
pub mod character_services_projection;
pub mod character_services_v2;
pub mod coins;
pub mod creation_policy;
pub mod descriptor;
pub mod event_instances;
pub mod http1_mtls;
pub mod journal;
pub mod public_projections;
pub mod recovery_locator;
pub mod restore_notice;
pub mod runtime_status;
pub mod scope_assignment;
pub mod store;
pub mod transfer_placement;
pub mod world_event_outcomes;
pub(crate) fn character_services_consumer_limits(
    operation: descriptor::Operation,
) -> Option<usize> {
    use descriptor::Operation::*;
    match operation {
        ListPendingCharacterCommandsV2 => Some(8192),
        ReadCharacterCommandIntentV2 => Some(4096),
        PublishCharacterCommandReceiptV2
        | PublishCharacterServiceStateV2
        | PublishCharacterServiceWatermarkV2 => Some(256),
        _ => None,
    }
}
pub const HANDSHAKE_INBOUND_BYTES: usize = 65_536;
/// First-slice profile of one purpose client.
pub const PIPELINE_SLOTS: usize = 2;
pub const QUEUED_REQUESTS: usize = 8;
/// NSRC-PIPELINE-SLOTS and NSRC-QUEUE-ENTRIES of the admission evidence of one node, for 200
/// logins at the same moment.
pub const ADMISSION_PIPELINE_SLOTS: usize = 32;
pub const ADMISSION_QUEUED_REQUESTS: usize = 200;
/// NSRC-QUEUE-WAIT-MS.
const QUEUE_WAIT: std::time::Duration = std::time::Duration::from_millis(1_000);
pub const CONNECT_DEADLINE_MS: u64 = 1_000;
pub const HANDSHAKE_DEADLINE_MS: u64 = 2_000;
pub const EXCHANGE_DEADLINE_MS: u64 = 3_000;
#[derive(Debug)]
pub enum SourceError {
    InvalidDescriptor,
    CapacityExceeded,
    InvalidInput,
    Unauthorized,
    Unavailable,
    /// The bootstrap intent exchange exceeded a transport deadline.
    TimedOut,
    /// The authenticated bootstrap intent endpoint returned HTTP 503.
    ServiceUnavailable,
    /// A `200` whose body exceeds the bound, where the caller asked to tell it
    /// apart from any other over-capacity response.
    OversizedOk,
    Io(io::Error),
    Tls(rustls::Error),
}
impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDescriptor => "invalid source descriptor",
            Self::CapacityExceeded => "native source capacity exceeded",
            Self::InvalidInput => "invalid native source input",
            Self::Unauthorized => "native source unauthorized",
            Self::Unavailable => "native source unavailable",
            Self::TimedOut => "native source timed out",
            Self::ServiceUnavailable => "native source service unavailable",
            Self::OversizedOk => "native source success body over its bound",
            Self::Io(_) => "native source I/O unavailable",
            Self::Tls(_) => "native source TLS unavailable",
        })
    }
}
impl std::error::Error for SourceError {}
impl From<io::Error> for SourceError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<rustls::Error> for SourceError {
    fn from(e: rustls::Error) -> Self {
        Self::Tls(e)
    }
}
#[derive(Debug)]
pub struct TransientCapacity {
    active: tokio::sync::Semaphore,
    queued: std::sync::atomic::AtomicUsize,
    queue: usize,
}
impl Default for TransientCapacity {
    fn default() -> Self {
        Self::new()
    }
}
impl TransientCapacity {
    pub const fn new() -> Self {
        Self::with_limits(PIPELINE_SLOTS, QUEUED_REQUESTS)
    }
    /// The capacity all logins of one node share.
    pub const fn admission() -> Self {
        Self::with_limits(ADMISSION_PIPELINE_SLOTS, ADMISSION_QUEUED_REQUESTS)
    }
    const fn with_limits(slots: usize, queue: usize) -> Self {
        Self {
            active: tokio::sync::Semaphore::const_new(slots),
            queued: std::sync::atomic::AtomicUsize::new(0),
            queue,
        }
    }
    pub fn try_queue(&self) -> Result<QueuePermit<'_>, SourceError> {
        self.queued
            .try_update(
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
                |n| (n < self.queue).then_some(n + 1),
            )
            .map_err(|_| SourceError::CapacityExceeded)?;
        Ok(QueuePermit {
            owner: self,
            active: None,
            queued_at: std::time::Instant::now(),
        })
    }
}
pub struct QueuePermit<'a> {
    owner: &'a TransientCapacity,
    active: Option<tokio::sync::SemaphorePermit<'a>>,
    queued_at: std::time::Instant,
}
impl<'a> QueuePermit<'a> {
    pub(crate) fn require_active(&self) -> Result<(), SourceError> {
        if self.active.is_some() {
            Ok(())
        } else {
            Err(SourceError::CapacityExceeded)
        }
    }
    /// Takes a free slot now. A request that already waits in [`Self::activate`] goes first.
    pub fn try_activate(&mut self) -> Result<(), SourceError> {
        self.queue_wait_left()?;
        let slot = self
            .owner
            .active
            .try_acquire()
            .map_err(|_| SourceError::CapacityExceeded)?;
        self.occupy(slot);
        Ok(())
    }
    /// Waits for a slot in arrival order, until the queue wait since `try_queue` has passed.
    pub async fn activate(&mut self) -> Result<(), SourceError> {
        let left = self.queue_wait_left()?;
        let slot = tokio::time::timeout(left, self.owner.active.acquire())
            .await
            .map_err(|_| SourceError::Unavailable)?
            .map_err(|_| SourceError::Unavailable)?;
        self.occupy(slot);
        Ok(())
    }
    fn queue_wait_left(&self) -> Result<std::time::Duration, SourceError> {
        if self.active.is_some() {
            return Err(SourceError::CapacityExceeded);
        }
        QUEUE_WAIT
            .checked_sub(self.queued_at.elapsed())
            .filter(|left| !left.is_zero())
            .ok_or(SourceError::Unavailable)
    }
    fn occupy(&mut self, slot: tokio::sync::SemaphorePermit<'a>) {
        self.leave_queue();
        self.active = Some(slot);
    }
    fn leave_queue(&self) {
        self.owner
            .queued
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}
impl Drop for QueuePermit<'_> {
    fn drop(&mut self) {
        // An occupied slot is returned by its own permit.
        if self.active.is_none() {
            self.leave_queue();
        }
    }
}

/// Executes only transport and decoding. The caller retains the active permit
/// through publication or definitive reconciliation; this function cannot publish.
pub async fn query(
    descriptor: &descriptor::ProducerDescriptor,
    request: &crate::admission_evidence::Request<'_>,
    permit: &mut QueuePermit<'_>,
) -> Result<crate::admission_evidence::Response, SourceError> {
    use crate::admission_evidence::{Request, decode_response, encode_request};
    use descriptor::Operation;
    permit.require_active()?;
    let operation = match request {
        Request::Account {
            recovery: false, ..
        } => Operation::ReadAccountSecurityV1,
        Request::Account { recovery: true, .. } => Operation::ReadRecoveryAccountSecurityV2,
        Request::Trust {
            recovery: false, ..
        } => Operation::ReadFreshSigningTrustV1,
        Request::Trust { recovery: true, .. } => Operation::ReadRecoverySigningTrustV2,
    };
    let started = tokio::time::Instant::now();
    let encoded = encode_request(request).map_err(|_| SourceError::InvalidInput)?;
    let raw = http1_mtls::exchange(descriptor, operation, &encoded, permit).await?;
    let decoded = decode_response(request, &descriptor.source_authority, &raw)
        .map_err(|_| SourceError::InvalidInput)?;
    if started.elapsed() >= std::time::Duration::from_millis(EXCHANGE_DEADLINE_MS) {
        return Err(SourceError::Unavailable);
    }
    Ok(decoded)
}

/// Configured issuer namespace of the Character bootstrap-intent producer.
pub const CHARACTER_BOOTSTRAP_INTENT_ISSUER: &str = "OTERYN_PLATFORM_CHARACTER_AUTHORITY";
const CHARACTER_BOOTSTRAP_INTENT_REQUEST_BYTES: usize = 256;
const CHARACTER_BOOTSTRAP_INTENT_RESPONSE_BYTES: usize = 4096;

/// Narrow `CHARACTER_AUTHENTICATED_BOOTSTRAP_INTENT_V1` reconciliation read over
/// the purpose-separated TLS 1.3 mTLS producer. Transport only: the exact
/// bounded body is returned for the Game intent decoder. Every non-200 producer
/// outcome fails closed. Preserve HTTP 503 and transport timeouts so the node
/// can retry those without retrying missing or rejected intents.
pub async fn read_character_bootstrap_intent(
    descriptor: &descriptor::ProducerDescriptor,
    request_body: &str,
    permit: &mut QueuePermit<'_>,
) -> Result<Vec<u8>, SourceError> {
    permit.require_active()?;
    if descriptor.source_authority != CHARACTER_BOOTSTRAP_INTENT_ISSUER {
        return Err(SourceError::InvalidDescriptor);
    }
    if request_body.is_empty() || request_body.len() > CHARACTER_BOOTSTRAP_INTENT_REQUEST_BYTES {
        return Err(SourceError::InvalidInput);
    }
    let started = tokio::time::Instant::now();
    let (status, raw) = http1_mtls::exchange_with_status(
        descriptor,
        descriptor::Operation::ReadCharacterBootstrapIntentV1,
        request_body,
        permit,
    )
    .await
    .map_err(|error| match error {
        // Status-aware exchanges use Unavailable for connect, handshake or exchange deadlines.
        SourceError::Unavailable => SourceError::TimedOut,
        error => error,
    })?;
    match status {
        200 => {}
        503 => return Err(SourceError::ServiceUnavailable),
        _ => return Err(SourceError::Unavailable),
    }
    if raw.is_empty() || raw.len() > CHARACTER_BOOTSTRAP_INTENT_RESPONSE_BYTES {
        return Err(SourceError::InvalidInput);
    }
    if started.elapsed() >= std::time::Duration::from_millis(EXCHANGE_DEADLINE_MS) {
        return Err(SourceError::TimedOut);
    }
    Ok(raw)
}
