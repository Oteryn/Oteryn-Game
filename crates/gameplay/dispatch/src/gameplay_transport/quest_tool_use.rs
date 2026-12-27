//! Selected quest tools retain a live target through the fenced value commit.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::UseIntent;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_tool_use::CELESTIAL_CHART_UTC_MS;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_tool_use::CarriedQuestUseRead;
mod carried_demand;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn use_carried_quest_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        corpse: Option<[u8; 16]>,
        views: Option<&super::item_view::SessionItemView>,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_carried_quest_item(
                actor,
                command,
                intent,
                source,
                corpse,
                views,
                visible_target,
            )
            .await
    }
}
