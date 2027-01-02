//! Refresh the derived contribution under the current Character and physical actor fences.
use super::*;
use crate::foundation::{ExactActorRef, GameSessionId};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn refresh_cyclopedia_speed(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<u16> {
        self.progression()
            .refresh_cyclopedia_speed(actor, session)
            .await
    }

    pub(super) async fn cyclopedia_speed_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> GuildReply {
        self.progression()
            .cyclopedia_speed_wire(admitted, id, payload)
            .await
    }
}
