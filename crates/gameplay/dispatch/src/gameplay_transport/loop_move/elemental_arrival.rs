//! The Elemental Spheres arrivals of `oteryn-gameplay-dispatch-movement`.
use super::ComposedFreshAdmission;
use crate::durability::spell_owner_commit::SpellLanePermit;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::elemental_arrival::PendingElementalArrival;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drain_elemental_altar_bosses(&self) {
        self.movement().drain_elemental_altar_bosses().await
    }

    pub(in crate::gameplay_transport) async fn drain_elemental_altar_boss_unit(&self) {
        self.movement().drain_elemental_altar_boss_unit().await
    }

    pub(in crate::gameplay_transport) async fn resolve_elemental_arrival(
        &self,
        permit: &mut SpellLanePermit,
        pending: PendingElementalArrival,
    ) {
        self.movement()
            .resolve_elemental_arrival(permit, pending)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn fixture_interrupt_dreamer_ring_commit(
        &self,
        session: crate::foundation::GameSessionId,
        command: u64,
    ) -> Result<(), String> {
        self.movement()
            .fixture_interrupt_dreamer_ring_commit(session, command)
    }
}
