//! Resolve source USE facts through the existing custody and composed map owners.
use super::*;
#[cfg(test)]
use crate::durability::item_use::soul_war_source::QualifiedSoulWarUseTarget;
#[cfg(test)]
use crate::foundation::CommandRef;
use oteryn_protocol_oteryn::world_object::UseIntent;

#[cfg(test)]
#[path = "soul_war_source/test_pause.rs"]
mod test_pause;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The returned entry is read from the actual fenced backpack tree. The
    /// caller must pass that same entry and proof to the paired Item/Quest owner.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn qualify_soul_war_source_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<(BackpackEntry, QualifiedSoulWarUseTarget, String, String)> {
        self.quests()
            .qualify_soul_war_source_use(actor, command, intent, source, target)
            .await
    }

    pub(in crate::gameplay_transport) async fn dispatch_soul_war_source_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .dispatch_soul_war_source_use(actor, command, intent, source, target)
            .await
    }

    /// Continue the original source action before another native owner turn.
    /// This also settles a cancelled client future without requiring a new USE.
    pub(in crate::gameplay_transport) async fn drain_retained_soul_war_uses(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), crate::gameplay_transport::source_death::KillDrainError> {
        self.quests().drain_retained_soul_war_uses(permit).await
    }

    /// The last disconnected player has no connected native tick. Lifecycle
    /// recovery therefore settles only this actor's original retained USE.
    pub(in crate::gameplay_transport) async fn recover_pending_soul_war_source_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.quests()
            .recover_pending_soul_war_source_use(actor, session)
            .await
    }
}
