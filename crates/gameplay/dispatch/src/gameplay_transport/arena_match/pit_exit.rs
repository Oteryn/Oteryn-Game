//! Crystal ff7ede59 svargrond_arena.lua: pillar=1841, teleport=5022.
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ExactActorRef;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn step_arena_exit(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: crate::foundation::MovementPositionSnapshot,
    ) -> crate::foundation::MovementPositionSnapshot {
        self.quests()
            .step_arena_exit(permit, actor, session, entered)
            .await
    }
}
