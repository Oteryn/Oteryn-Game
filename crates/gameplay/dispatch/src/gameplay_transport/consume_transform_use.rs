//! Production USE routes for carried conversions and lottery tickets.
use super::connection::{UseCommand, UseOutcome};
use super::{ComposedFreshAdmission, item_view::ItemKey};
use crate::foundation::ExactActorRef;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::consume_transform_use::CONSUME_TRANSFORM_LOST_ACK;
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_consume_transform(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_consume_transform(actor, command, intent, source, target)
            .await
    }

    pub(super) async fn use_lottery_ticket(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<Option<UseOutcome>> {
        self.items().use_lottery_ticket(actor, command, item).await
    }
}
