use super::*;
#[cfg(test)]
use crate::monster_owner_cycle::respawn_job::RespawnExit;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn grizzly_boss_pass(
        &self,
    ) -> Result<bool, RespawnExit> {
        self.quests().grizzly_boss_pass().await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn reconcile_grizzly_boss(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().reconcile_grizzly_boss(session).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn remember_grizzly_return(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entry: &GrizzlyBossEntry,
    ) {
        self.quests().remember_grizzly_return(actor, session, entry);
    }
}
