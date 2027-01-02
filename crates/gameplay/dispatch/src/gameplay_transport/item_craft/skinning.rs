//! P01 skinning uses a current carried tool and the exact selected durable corpse handle.
use super::*;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::skinning::FAIL_SKINNING_PROJECTION;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_skinning(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_skinning(actor, command, intent, source, target)
            .await
    }
}
