//! Q10=B: clear a proven empty room immediately through its existing native owner.
//! The exact ACTIVE visit is re-read before physical cleanup, so an old timer or
//! retry can never remove the creature belonging to a subsequent room visit.
use super::*;
#[cfg(test)]
use crate::monster_owner_cycle::respawn_job::RespawnExit;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn retire_grizzly_visit(
        &self,
        permit: &SpellLanePermit,
        original: &GrizzlyBossEntry,
        deadline_only: bool,
    ) -> Result<bool, RespawnExit> {
        self.quests()
            .retire_grizzly_visit(permit, original, deadline_only)
            .await
    }
}
