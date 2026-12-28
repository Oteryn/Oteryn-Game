//! Checkpoint a paid movement and restore the paid source scene on a rebuilt map.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn restore_paid_quest_scene(
        &self,
        map: &BundleMap,
    ) -> Option<()> {
        self.quests().restore_paid_quest_scene(map).await
    }
}
