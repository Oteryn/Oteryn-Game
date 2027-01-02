//! Crystal 201189f8 fishing.lua routes the owned fishing rod into Arbaziloth's shield.
use super::*;
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_arbaziloth_rod(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        self.items()
            .use_arbaziloth_rod(actor, command, intent, source)
            .await
    }
}
