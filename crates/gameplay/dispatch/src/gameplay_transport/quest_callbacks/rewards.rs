//! Deliver an earned shrine item through the existing once-claim MINT owner.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn deliver_monk_reward(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        callback: &Callback,
        fence: CurrentCharacterGameplayFence,
    ) -> Option<UseDisposition> {
        self.quests()
            .deliver_monk_reward(actor, command, callback, fence)
            .await
    }
}
