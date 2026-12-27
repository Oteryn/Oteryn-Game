//! Source boss portals use the existing movement, quest and native creature owners.
//! A durable room visit retains the original exit and deadline across relog/restart.
use super::ComposedFreshAdmission;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::grizzly_boss::{GrizzlyBossEntry, GrizzlyBossEntryState};
use crate::durability::spell_owner_commit::SpellLanePermit;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
#[cfg(test)]
use oteryn_gameplay_quests::quest::grizzly_adams as quest;

use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_boss::Pending;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_boss::{Room, local, room};

mod cleanup;
mod retire;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "grizzly_boss/tests.rs"]
mod tests;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn step_grizzly_boss(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        self.quests()
            .step_grizzly_boss(permit, actor, session, origin, entered)
            .await
    }

    async fn execute_grizzly_boss(&self, permit: &SpellLanePermit, pending: &Pending) -> bool {
        self.quests().execute_grizzly_boss(permit, pending).await
    }
}
