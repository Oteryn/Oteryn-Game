//! A carried item used on a creature or an object of a boss fight. The fight checks its row's
//! rules and keeps the place of the use; the item is then taken by the durable owner with no
//! runtime lock held, and only a taken item runs the rules. An item that the player keeps
//! runs them at once. A use whose durable answer got lost is settled from its receipt.
use super::*;
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_fight_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        arg4: (Option<ItemKey>, Option<ItemKey>),
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_fight_item(actor, command, intent, arg4)
            .await
    }

    pub(in crate::gameplay_transport) async fn settle_lost_uses(&self) {
        self.quests().settle_lost_uses().await;
    }

    pub(in crate::gameplay_transport) async fn settle_lost_uses_of(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().settle_lost_uses_of(session).await
    }
}
