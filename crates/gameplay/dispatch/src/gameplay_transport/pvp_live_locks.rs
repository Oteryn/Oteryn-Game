//! Live combat locks and their fenced readmission refresh.
use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::{logout_blocked, logout_deadline, pz_blocked};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::lock_mut;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::locks::{PvpBlocker, tracked};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn refresh_pvp_locks(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> bool {
        self.combat().refresh_pvp_locks(actor, session).await
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_transport(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        generation: Option<u64>,
    ) -> bool {
        self.combat()
            .refresh_pvp_locks_for_transport(actor, session, generation)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_result(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        generation: Option<u64>,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.combat()
            .refresh_pvp_locks_result(actor, session, generation)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.combat()
            .refresh_pvp_locks_for_step(actor, session, generation)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.combat()
            .refresh_pvp_locks_for_use(actor, session)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.combat()
            .refresh_pvp_locks_for_logout(actor, session)
            .await
    }
}
