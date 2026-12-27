//! W05b source step events, bound to selected compiler-admitted daily layers.
use super::ComposedFreshAdmission;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};

#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::daily_world_gates::fury_admitted;

// Crystal 201189f fury_gates.lua:5–15; values are legacy z, as in movement's sealed proof.

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn step_daily_world_gate(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        self.quests()
            .step_daily_world_gate(permit, actor, session, origin, entered)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "daily_world_gates/tests.rs"]
mod tests;
