//! I19 use-with adapter. The craft receipt, resource save and live successor share one window.
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::enchanting::PendingEnchanting;

pub(in crate::gameplay_transport) fn park(
    pending: PendingEnchanting,
) -> Box<dyn std::any::Any + Send> {
    Box::new(
        super::super::actor_spell::native_combat_cast::UnresolvedSpellCommit::Enchanting(Box::new(
            pending,
        )),
    )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Outer None declines a different source; inner None closes an uncertain acknowledgement.
    pub(super) async fn use_enchanting(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<Option<UseOutcome>> {
        self.items()
            .use_enchanting(actor, command, intent, source, target)
            .await
    }

    pub(in crate::gameplay_transport) async fn resolve_enchanting(
        &self,
        permit: &mut SpellLanePermit,
        pending: PendingEnchanting,
    ) {
        self.items().resolve_enchanting(permit, pending).await;
    }
}
