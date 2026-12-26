//! The stored values a swing is decided from: the channel's proven copies, or one read.
//!
//! These values choose and shape a swing. Each durable write that follows, such as the shot
//! payment or a kill, keeps its own fence and reads its own rows again.
use super::*;
use crate::durability::task_board::BountyTalismanSnapshot;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::swing_inputs::SwingInputs;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn swing_inputs(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        patient: bool,
    ) -> Option<SwingInputs> {
        self.combat().swing_inputs(actor, session, patient).await
    }

    pub(super) async fn swing_talisman(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Arc<BountyTalismanSnapshot>> {
        self.combat().swing_talisman(actor, session).await
    }
}
