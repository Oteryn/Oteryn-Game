//! Flask-on-dispenser is an ordinary USE_WITH, composed with the item action owner.
use super::*;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::dispenser::{DISPENSER_ACK_BARRIER, DISPENSER_COLLISION_BARRIER};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn with_dispenser_lost_ack<F: std::future::Future>(
        &self,
        future: F,
    ) -> F::Output {
        self.items().with_dispenser_lost_ack(future).await
    }

    pub(in crate::gameplay_transport) async fn use_dispenser(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_dispenser(actor, command, intent, source, target)
            .await
    }
}
