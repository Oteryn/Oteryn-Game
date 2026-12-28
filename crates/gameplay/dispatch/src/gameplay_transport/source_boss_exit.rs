//! Crystal201189 boss_lever.lua:337-338 / teleport.lua:5-27: Ahau's
//! Player-only STEP exit is a shared Instance return, never a Channel teleport.
use super::ComposedFreshAdmission;
#[cfg(test)]
use super::connection::AdmittedSession;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use oteryn_gameplay_entities::carrier::native_translation_events::CommittedMovementOccurrence;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_boss_exit::SourceBossExitProof;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn publish_source_death_portal(&self, creature: &str) -> bool {
        self.quests().publish_source_death_portal(creature).await
    }

    pub(super) async fn source_boss_exit_after_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        moved_to: Option<oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation>,
    ) {
        self.quests()
            .source_boss_exit_after_movement(actor, session, moved_to)
            .await;
    }

    #[cfg(test)]
    pub(super) async fn source_boss_exit_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: CommittedMovementOccurrence,
    ) {
        self.quests()
            .source_boss_exit_movement(actor, session, movement)
            .await;
    }
    #[cfg(test)]
    pub(super) async fn emit_source_boss_exit_effect(
        &self,
        admitted: AdmittedSession,
    ) -> Result<u64, ()> {
        self.quests().emit_source_boss_exit_effect(admitted).await
    }
}
