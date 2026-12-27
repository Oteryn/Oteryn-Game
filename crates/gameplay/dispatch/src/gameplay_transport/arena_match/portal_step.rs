//! M51 native source action25200. Crystal201189f
//! data-global/scripts/quests/svargrond_arena/movements_arena_pit.lua:24-64.
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, MovementPositionSnapshot};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::portal_step::ARENA_PORTAL_COMMIT_BARRIER;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn step_arena_portal(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        self.quests()
            .step_arena_portal(permit, actor, session, origin, entered)
            .await
    }
}
