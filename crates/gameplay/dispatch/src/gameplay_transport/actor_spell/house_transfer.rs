//! Move the existing actor's data across one committed native House handoff.
//! The new GameSession has its own ingress; clocks, vitals and owned values do
//! not become a new login. Saved CommandRefs and unresolved writers never move.
use super::*;
use crate::gameplay_transport::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn prepare_house_transfer_checkpoints(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<bool, crate::durability::DurabilityError> {
        self.combat()
            .prepare_house_transfer_checkpoints(actor, session)
            .await
    }
}
