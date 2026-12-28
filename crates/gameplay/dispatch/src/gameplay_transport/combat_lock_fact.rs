//! D1213: one read of the existing actor/session combat owner, on its semantic axis.
use super::ComposedFreshAdmission;
use crate::foundation::{ExactActorRef, GameSessionId};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::{CombatLockFact, PvpLockSource};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn combat_lock_fact(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> CombatLockFact {
        self.combat().combat_lock_fact(actor, session).await
    }
}
