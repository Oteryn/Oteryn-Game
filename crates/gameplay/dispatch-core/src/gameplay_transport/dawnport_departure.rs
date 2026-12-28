//! Core part of `gameplay_transport::dawnport_departure`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::UseCommand;
use crate::durability::character_last_position::FinalLastPosition;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone)]
pub struct Pending {
    pub actor: ExactActorRef,
    pub command: UseCommand,
    pub unique: u16,
    pub digest: [u8; 32],
    pub placed: FinalLastPosition,
}

#[derive(Default)]
pub struct Departures {
    pub records: Mutex<HashMap<GameSessionId, Pending>>,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_after_commit: std::sync::atomic::AtomicBool,
}

impl Departures {
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut records) = self.records.lock() {
            records.remove(&session);
        }
    }
    pub fn held(&self, session: GameSessionId) -> bool {
        self.records
            .lock()
            .map_or(true, |records| records.contains_key(&session))
    }
}
