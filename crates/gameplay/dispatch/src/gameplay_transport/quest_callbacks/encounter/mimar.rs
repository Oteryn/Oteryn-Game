//! Source-bound cannon use and recurring vulnerability in the excavation room.
use super::*;
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::UseIntent;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::mimar::Attempt;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_mimar_crystal(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        selected: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_mimar_crystal(actor, command, intent, selected)
            .await
    }
}
