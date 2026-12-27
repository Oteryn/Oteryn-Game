//! Literal Soul War source recipes through the shared native handoff owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::content::bosses::activity_template::QualifiedActivityRoomTemplate;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;

pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_entry::SoulWarCatalogueError;
use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_entry::source;
pub(super) use oteryn_protocol_oteryn::boss_encounter::soul_war_room_key as is_soul_war;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn soul_war_source_qualified(&self, key: &str) -> bool {
        self.quests().soul_war_source_qualified(key).await
    }
    pub(super) fn soul_war_template(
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
            .qualify_soul_war_activity_template(room, revision, kind)
            .map_err(|_error| {
                #[cfg(test)]
                eprintln!("PR3056_SOUL_WAR_ENTRY stage=qualified_template refusal={_error:?}");
                ActivityRefusal::ContentUnavailable
            })
    }
    pub(super) async fn prepare_soul_war_catalogue(
        &self,
        admitted: AdmittedSession,
        key: &str,
    ) -> Result<(), SoulWarCatalogueError> {
        self.quests()
            .prepare_soul_war_catalogue(admitted, key)
            .await
    }
    pub(super) async fn ensure_soul_war_definition_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        self.quests()
            .ensure_soul_war_definition_runtime(definition)
            .await
    }
}
