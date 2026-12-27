//! W19b seed USE stays on the ordinary craft / consume-transform path.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_planting(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_planting(actor, command, intent, source, target)
            .await
    }
}
