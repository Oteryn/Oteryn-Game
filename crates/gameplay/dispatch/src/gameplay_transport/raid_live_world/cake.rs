//! Crystal data-global/scripts/quests/a_piece_of_cake/movements_extraction_spot.lua:
//! 26-49: a live Cake Golem entering an actual machine is extracted, without a kill.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn extract_cake_machine_subjects(
        &self,
        firing: [u8; 16],
    ) -> Result<Vec<RaidSpawnIdentity>, ()> {
        self.quests().extract_cake_machine_subjects(firing).await
    }
}
