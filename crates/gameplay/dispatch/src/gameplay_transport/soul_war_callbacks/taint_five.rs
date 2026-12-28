//! The real native one-second player cadence, after periodic conditions.
use super::super::ComposedFreshAdmission;
use super::*;
use crate::foundation::GameSessionId;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn tick_soul_war_fifth_taint(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, super::super::actor_spell::ActorVitals)> {
        self.quests()
            .tick_soul_war_fifth_taint(actor, session)
            .await
    }
}
