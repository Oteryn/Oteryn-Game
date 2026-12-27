//! USE cosmetic items through the shared item-action transaction and existing Premium owner.
pub(super) mod capture_commit;
pub(super) mod quest_targets;

use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::foundation::ExactActorRef;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::cosmetic_item_use::QuestItemCommand;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_cosmetic_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_cosmetic_item_impl(actor, command, intent, source)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn finish_cosmetic_item(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        receipt: crate::durability::consume_transform::ConsumeTransformResult,
    ) -> Result<UseOutcome, ()> {
        self.items()
            .finish_cosmetic_item(actor, request, receipt)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_carried_item_disguise(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_carried_item_disguise(actor, command, intent, source)
            .await
    }

    pub(super) async fn use_carried_quest_item_targeted(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_carried_quest_item_targeted(actor, command, intent, source, target)
            .await
    }

    pub(super) async fn bigfoot_tool_feedback(
        &self,
        request: QuestItemCommand,
        tool: &str,
        views: Option<&super::item_view::SessionItemView>,
        used_on: &oteryn_protocol_oteryn::world_object::MapUseTarget,
        target: Option<ItemKey>,
        inventory: &crate::durability::item_use::ItemUseInventory,
    ) -> Result<Option<UseDisposition>, ()> {
        self.items()
            .bigfoot_tool_feedback(request, tool, views, used_on, target, inventory)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn use_carried_quest_item_selected(
        &self,
        request: QuestItemCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        disguise_only: bool,
        prepared: Option<super::quest_tool_use::CarriedQuestUseRead<'_>>,
        views: Option<&super::item_view::SessionItemView>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_carried_quest_item_selected(
                request,
                intent,
                source,
                target,
                disguise_only,
                prepared,
                views,
            )
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_quest_corpse(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: ItemKey,
        intent: &UseIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_quest_corpse(actor, command, target, intent)
            .await
    }
}
