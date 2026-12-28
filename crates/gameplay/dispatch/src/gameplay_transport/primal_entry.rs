//! Source-qualified Primal lever admission through the shared W02 handoff owner.

use super::ComposedFreshAdmission;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_entry::BOSS;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_entry::is_primal;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn ensure_primal_definition_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        self.quests()
            .ensure_primal_definition_runtime(definition)
            .await
    }
}
