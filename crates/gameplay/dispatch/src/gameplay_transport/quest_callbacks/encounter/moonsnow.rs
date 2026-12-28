//! Owner-cycle work for the solo eastern Citadel encounter.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn try_moonsnow_fiddle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: super::super::super::item_view::ItemKey,
    ) -> Option<UseOutcome> {
        self.quests()
            .try_moonsnow_fiddle(actor, command, item)
            .await
    }
}
