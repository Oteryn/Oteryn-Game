//! Core part of `gameplay_transport::soul_war_cloak_blood::step`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::creature_source_items::CloakBloodPlayerStep;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use std::sync::atomic::AtomicUsize;

#[derive(Debug)]
pub struct PendingBloodStep {
    pub source: CloakBloodPlayerStep,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub maximum_health: u32,
    pub cell: (i32, i32, i16),
    pub applied: AtomicUsize,
}

#[cfg(any(test, feature = "test-support"))]
impl PendingBloodStep {
    pub fn source_for_test(&self) -> &CloakBloodPlayerStep {
        &self.source
    }
}
