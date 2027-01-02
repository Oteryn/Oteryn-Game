//! A cancelled ordinary USE keeps its prepared owner effect until its exact
//! receipt is known. Reconciliation never executes the item action again.
use super::*;
use crate::foundation::GameSessionId;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn reconcile_pending_item_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.items()
            .reconcile_pending_item_effects(actor, session)
            .await
    }
}
