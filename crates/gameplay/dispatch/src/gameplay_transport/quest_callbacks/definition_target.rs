//! Ground handles share the World callback's selected-tool transaction.
use super::*;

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
