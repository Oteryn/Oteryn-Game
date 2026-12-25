use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

#[derive(Debug, Default)]
pub(super) enum Phase {
    #[default]
    Playing,
    Pending(Instant),
    Done,
}

/// Shared by the session worker and its shell. Playing permits ordinary exchanges.
/// An activated Logout enters Pending and permits only Logout. Refusal retires pending
/// work before returning to Playing. Acceptance enters Done for the rest of the
/// admission. A committed activity handoff retires the source admission's request.
#[derive(Debug, Clone, Default)]
pub struct LogoutGate(Arc<Mutex<Phase>>);

/// A single registered wire attempt. The session writes the command ID at the first
/// positive write, and the owner can invalidate an attempt that still has zero bytes.
#[derive(Clone, Debug)]
pub struct ExchangeProgress {
    gate: LogoutGate,
    state: Arc<ExchangeState>,
}

#[derive(Debug, Default)]
struct ExchangeState {
    first_write: AtomicU64,
    house_ack: std::sync::OnceLock<crate::GatedCommandResult>,
}

impl ExchangeProgress {
    const REVOKED: u64 = u64::MAX;

    pub fn command_id(&self) -> Option<u64> {
        match self.state.first_write.load(Ordering::Acquire) {
            0 | Self::REVOKED => None,
            command_id => Some(command_id),
        }
    }

    /// Records a write in a synthetic transport while honoring this attempt's fence.
    #[cfg(feature = "test-support")]
    pub fn fixture_first_write(&self, command_type: u32, command_id: u64) -> bool {
        let Some(_fence) = self.gate.permit(command_type) else {
            return false;
        };
        if command_id == 0 || command_id == Self::REVOKED || !self.permits_first_write(&self.gate) {
            return false;
        }
        self.sent(command_id);
        true
    }

    pub(super) fn permits_first_write(&self, gate: &LogoutGate) -> bool {
        Arc::ptr_eq(&self.gate.0, &gate.0) && self.state.first_write.load(Ordering::Acquire) == 0
    }

    pub(crate) fn record_house_ack(&self, ack: &crate::GatedCommandResult) {
        if self.command_id() == Some(ack.command_id) {
            let _ = self.state.house_ack.set(ack.clone());
        }
    }

    /// Read a validated House acknowledgement when cancelling the destination snapshot read.
    pub fn house_ack(&self) -> Option<crate::GatedCommandResult> {
        self.state.house_ack.get().cloned()
    }

    pub(super) fn sent(&self, command_id: u64) {
        self.state.first_write.store(command_id, Ordering::Release);
    }
}

impl LogoutGate {
    fn lock(&self) -> MutexGuard<'_, Phase> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_closed(&self) -> bool {
        !matches!(*self.lock(), Phase::Playing)
    }

    /// The server accepted the logout, so no later reply can change this admission.
    pub(super) fn is_ended(&self) -> bool {
        matches!(*self.lock(), Phase::Done)
    }

    pub fn requested_at(&self) -> Option<Instant> {
        match *self.lock() {
            Phase::Pending(at) => Some(at),
            Phase::Playing | Phase::Done => None,
        }
    }

    pub(super) fn permit(&self, command_type: u32) -> Option<MutexGuard<'_, Phase>> {
        let phase = self.lock();
        match *phase {
            Phase::Playing => Some(phase),
            Phase::Pending(_)
                if command_type == oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT =>
            {
                Some(phase)
            }
            _ => None,
        }
    }
}

/// The mailbox's non-clonable authority to change a logout fence.
#[derive(Debug, Default)]
pub struct LogoutGateOwner(LogoutGate);

impl LogoutGateOwner {
    pub fn fence(&self) -> &LogoutGate {
        &self.0
    }

    pub fn activate_logout_fence(&self, at: Instant) {
        *self.0.lock() = Phase::Pending(at);
    }

    pub fn reopen_logout_fence(&self) {
        *self.0.lock() = Phase::Playing;
    }

    pub fn finish_logout_fence(&self) {
        *self.0.lock() = Phase::Done;
    }

    pub fn new_exchange(&self) -> ExchangeProgress {
        ExchangeProgress {
            gate: self.0.clone(),
            state: Arc::default(),
        }
    }

    /// Invalidates zero-byte progress in the same critical section as the first write.
    pub fn revoke_exchanges<'a>(&self, exchanges: impl IntoIterator<Item = &'a ExchangeProgress>) {
        let _fence = self.0.lock();
        for exchange in exchanges {
            if exchange.permits_first_write(&self.0) {
                exchange
                    .state
                    .first_write
                    .store(ExchangeProgress::REVOKED, Ordering::Release);
            }
        }
    }
}
