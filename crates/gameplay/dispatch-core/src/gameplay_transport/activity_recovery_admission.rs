//! Core part of `gameplay_transport::activity_recovery_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use super::connection::ControllerBinding;
use crate::foundation::ControlLossMark;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU8;
use std::sync::atomic::Ordering;

pub const SERVING_ATTEMPT: u8 = 0;

pub const ABANDONED_ATTEMPT: u8 = 1;

pub const FINISHED_ATTEMPT: u8 = 2;

/// Inserted before the first possible durable mutation. Cancellation changes
/// only `phase`; the stream exclusion and exact proposed transport stay owned
/// by the registry until an admission-serialized read proves the outcome.
pub struct NativeActivityRecovery {
    pub prior: AdmittedSession,
    pub next: AdmittedSession,
    pub controller: ControllerBinding,
    pub inherited_loss: Option<ControlLossMark>,
    pub stream: Mutex<Option<super::session_ingress::ActivityStreamReservation>>,
    pub phase: AtomicU8,
    pub installed: AtomicBool,
}

impl NativeActivityRecovery {
    pub fn key(&self) -> Vec<u8> {
        self.controller.transport.to_bytes().to_vec()
    }
    pub fn release_stream(&self) -> Result<(), ()> {
        self.stream.lock().map_err(|_| ())?.take();
        Ok(())
    }
    pub fn abandoned(&self) -> bool {
        self.phase.load(Ordering::Acquire) == ABANDONED_ATTEMPT
    }
    pub fn blocks_transfer(&self, session: crate::foundation::GameSessionId) -> bool {
        self.next.game_session_id == session
            && self.phase.load(Ordering::Acquire) != FINISHED_ATTEMPT
            && (self.phase.load(Ordering::Acquire) == SERVING_ATTEMPT
                || !self.installed.load(Ordering::Acquire))
    }
}
