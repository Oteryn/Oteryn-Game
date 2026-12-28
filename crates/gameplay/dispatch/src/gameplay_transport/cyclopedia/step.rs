//! Discovery runs on the accepted movement path, including clients with no map window open.
use super::*;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn cyclopedia_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) {
        self.progression()
            .cyclopedia_step(actor, session, entered)
            .await;
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn npc_cyclopedia_membership(
        &self,
    ) -> Option<Vec<(u32, u32)>> {
        self.progression().npc_cyclopedia_membership()
    }
}
