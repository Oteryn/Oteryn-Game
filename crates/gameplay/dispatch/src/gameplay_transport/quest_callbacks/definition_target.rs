//! Ground handles share the World callback's selected-tool transaction.
use super::*;
use crate::durability::item_use::ItemUseInventory;
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn use_ground_definition_callback(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        target: Option<[u8; 16]>,
        inventory: &ItemUseInventory,
        encoded: &[u8],
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_ground_definition_callback(
                actor, command, intent, source, target, inventory, encoded,
            )
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_cult_initiate_corpse(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: super::super::item_view::ItemKey,
        intent: &[u8],
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_cult_initiate_corpse(actor, command, key, intent)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_koshei_corpse(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: super::super::item_view::ItemKey,
    ) -> Option<UseOutcome> {
        self.quests().use_koshei_corpse(actor, command, key).await
    }
}
