//! Instantiate only a qualified template in a fresh independently ready scope.
use super::ComposedFreshAdmission;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::activity_content::{
    ASSIGNMENT_READ_FAILURES, ASSIGNMENT_READ_PAUSE, AssignmentReadFault,
};

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn ensure_pinned_source_runtime(
        &self,
        source: crate::content::bosses::activity_template::PinnedActivitySourceRoom,
        initial_boss: Option<(&str, crate::foundation::MovementLocalPosition)>,
        capacity: usize,
    ) -> Result<super::activity_runtime::RegisteredRuntime<'a>, ActivityRefusal> {
        self.activities()
            .ensure_pinned_source_runtime(source, initial_boss, capacity)
            .await
    }

    pub(super) async fn ensure_activity_template_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        if super::primal_entry::is_primal(&definition.boss_key) {
            return self.ensure_primal_definition_runtime(definition).await;
        }
        self.activities()
            .ensure_activity_template_runtime(definition)
            .await
    }
}
