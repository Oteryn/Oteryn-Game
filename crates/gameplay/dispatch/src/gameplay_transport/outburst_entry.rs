//! Literal Outburst source recipe through the shared native handoff owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::content::bosses::activity_template::QualifiedActivityRoomTemplate;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::outburst_entry::is_outburst;
use oteryn_gameplay_dispatch_quests::gameplay_transport::outburst_entry::source;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn outburst_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let kind = source(key).ok_or(ActivityRefusal::ContentUnavailable)?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let room = self
            .activity_runtimes
            .source_room(kind)
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let revision = active
            .native_gameplay()
            .and_then(|n| n.training_formula())
            .map(|f| f.content_revision())
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        active
            .qualify_outburst_activity_template(room, revision)
            .map_err(|_| ActivityRefusal::ContentUnavailable)
    }

    pub(super) async fn prepare_outburst_catalogue(
        &self,
        admitted: AdmittedSession,
        key: &str,
    ) -> Result<(), ActivityRefusal> {
        self.quests()
            .prepare_outburst_catalogue(admitted, key)
            .await
    }
    pub(super) async fn ensure_outburst_definition_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        self.quests()
            .ensure_outburst_definition_runtime(definition)
            .await
    }
}
