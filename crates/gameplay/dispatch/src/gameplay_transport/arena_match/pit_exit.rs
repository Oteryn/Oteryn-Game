//! Crystal ff7ede59 svargrond_arena.lua: pillar=1841, teleport=5022.
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::pit_exit::pillar;

pub(super) fn owns_exit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    at: MovementLocalPosition,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::pit_exit::owns_exit(
        &owner.quests(),
        actor,
        session,
        at,
    )
}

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
