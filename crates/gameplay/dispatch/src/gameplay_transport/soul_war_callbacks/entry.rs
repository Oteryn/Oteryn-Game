//! Read the original committed lever-use time under the retained destination lane.
use super::*;
use crate::durability::quest_state::soul_war::CurrentSoulWarEntryClock;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::GameSessionId;

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn current_soul_war_entry_clock_with_permit(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_handoff: [u8; 16],
    ) -> Result<Option<(CurrentSoulWarEntryClock, u64)>, ()> {
        self.quests()
            .current_soul_war_entry_clock_with_permit(permit, actor, session, expected_handoff)
            .await
    }
}
