//! Production adapter of the shared Instance owner to Crystal's process-local encounter.
//! Crystal 201189f data-global/lib/others/soulpit.lua:31-140 and
//! data-global/scripts/quests/soulpit/soulpit_fight.lua:100-106.
use super::runtime::{SoulpitActivityBinding, SoulpitRuntimeError};
use crate::durability::activity_handoff::soulpit::SoulpitMembership;
use crate::gameplay_transport::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn leave_soulpit(
        &self,
        binding: SoulpitActivityBinding,
        members: &[SoulpitMembership],
        member: SoulpitMembership,
        now: u64,
    ) -> Result<(), SoulpitRuntimeError> {
        self.activities()
            .leave_soulpit(binding, members, member, now)
            .await
    }
}
