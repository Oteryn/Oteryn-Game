//! Reconcile retained spell and travel work before control loss.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn reconcile_spells_before_control_loss(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.combat()
            .reconcile_spells_before_control_loss(actor, session)
            .await
    }
}
