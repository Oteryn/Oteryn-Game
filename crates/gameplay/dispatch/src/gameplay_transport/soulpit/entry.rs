use super::super::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
    item_view::ItemKey,
};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Existing USE/use-with routing, with no new client-provided species, reward or room ID.
    pub(in crate::gameplay_transport) async fn use_soulpit_obelisk(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.activities()
            .use_soulpit_obelisk(actor, command, intent, source, target)
            .await
    }
}
