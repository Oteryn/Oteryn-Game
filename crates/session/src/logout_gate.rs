use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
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

impl LogoutGate {
    fn lock(&self) -> MutexGuard<'_, Phase> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn begin(&self, at: Instant) {
        *self.lock() = Phase::Pending(at);
    }

    pub fn reopen(&self) {
        *self.lock() = Phase::Playing;
    }

    pub fn finish(&self) {
        *self.lock() = Phase::Done;
    }

    pub fn is_closed(&self) -> bool {
        !matches!(*self.lock(), Phase::Playing)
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
