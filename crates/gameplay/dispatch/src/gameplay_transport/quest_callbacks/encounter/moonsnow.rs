//! Owner-cycle work for the solo eastern Citadel encounter.
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::moonsnow::Attempt;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::encounter::moonsnow::{ENTRY};

impl ComposedFreshAdmission<'_, '_, '_> {}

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
