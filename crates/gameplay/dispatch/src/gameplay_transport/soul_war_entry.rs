//! Literal Soul War source recipes through the shared native handoff owner.
use super::ComposedFreshAdmission;
#[cfg(test)]
use super::connection::AdmittedSession;
use crate::content::bosses::activity_template::QualifiedActivityRoomTemplate;
use crate::durability::activity_handoff::ActivityRefusal;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_entry::SoulWarCatalogueError;
use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_entry::source;
impl ComposedFreshAdmission<'_, '_, '_> {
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
    #[cfg(test)]
    pub(super) async fn prepare_soul_war_catalogue(
        &self,
        admitted: AdmittedSession,
        key: &str,
    ) -> Result<(), SoulWarCatalogueError> {
        self.quests()
            .prepare_soul_war_catalogue(admitted, key)
            .await
    }
}
