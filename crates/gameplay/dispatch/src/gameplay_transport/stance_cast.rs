//! Durable stance casting joins the existing Character writer to the actual
//! Channel-owned player state. One retained occurrence survives unknown outcomes.
use super::super::ComposedFreshAdmission;
use super::{SpellCastIntent, SpellCastOutcome};
use crate::foundation::{ExactActorRef, GameSessionId};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn cast_stance_with_readback_pause(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: SpellCastIntent,
        pause: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
    ) -> SpellCastOutcome {
        self.combat()
            .cast_stance_with_readback_pause(actor, session, command_id, intent, pause)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn reconcile_pending_stance_for_control_loss(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<SpellCastOutcome> {
        self.combat()
            .reconcile_pending_stance_for_control_loss(actor, session)
            .await
    }

    pub(in crate::gameplay_transport) async fn cast_durable_stance(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
    ) -> Option<SpellCastOutcome> {
        self.combat()
            .cast_durable_stance(actor, session, command_id, intent)
            .await
    }
}
