//! Literal Soul War source recipes through the shared native handoff owner.
use super::ComposedFreshAdmission;
#[cfg(test)]
use super::connection::AdmittedSession;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_entry::SoulWarCatalogueError;
impl ComposedFreshAdmission<'_, '_, '_> {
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
