use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// DEATH-ML-LOSS-1 (A13 §4.6, CP D1433, #2193 Codex P1 4304911161): the death's loss is
    /// priced from a build that holds the actor's trained progress, so a new death first
    /// force-saves the pending training. A death the retained receipts already hold is not new:
    /// its build was priced when it committed and its pending respawn refuses build writes, so
    /// the flush is skipped. `false` (an unknown save or a failed reconcile) keeps the actor
    /// dead for the next attempt; see [`death_flush_permits_settle`] for a fenced-out save.
    pub(in crate::gameplay_transport) async fn flush_training_before_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        death: actor_spell::PlayerDeath,
        releasing: bool,
    ) -> bool {
        // The database draws the lost items out of the gear that it knows, so what the player put
        // on or took off before the death is saved first, and so is what a weapon lost.
        if !self.settle_charges_before_death(session).await {
            return false;
        }
        self.save_items_of(session).await;
        let journal = self.states.journal.get();
        if journal.is_some_and(|journal| journal.owes_items(session)) {
            return false;
        }
        if !self.reconcile_pending_item_effects(actor, session).await
            || !super::super::item_use::gourmet::resolve(self, actor, session).await
            || !super::super::hireling::resolve_pending_lamp(self, actor, session).await
            || !self.stop_timed_actor(actor, session).await
        {
            return false;
        }
        if !super::super::item_use::gourmet::checkpoint(self, actor, session, true).await {
            return false;
        }
        match self
            .root
            .reconcile_character_death(self.character, death.occurrence)
            .await
        {
            Ok(Some(_)) => true,
            Ok(None) => {
                let mut save = self.save_spell_training(actor, session, true).await;
                // #2193 Codex P1 4306765047, 4307011952: a flush whose retained checkpoint
                // committed under a since-moved session fence replays that fence forever; its
                // durable receipt is applied first, on the live and the release path, and the
                // post-checkpoint training saves under the current fence.
                if save == actor_spell::TrainingSave::FencedOut
                    && self
                        .adopt_committed_training_checkpoint(actor, session)
                        .await
                {
                    save = self.save_spell_training(actor, session, true).await;
                }
                // #2193 Codex P1 4307011952: a fenced-out flush proves nothing committed (a
                // write the store refused as `AuthorityRejected` keeps its checkpoint and the
                // pending training only in memory), so whether the actor still holds training is
                // read back before the release may settle from the durable build.
                let training_left = save == actor_spell::TrainingSave::FencedOut && {
                    let runtime = self.runtime.lock().await;
                    self.states
                        .spell_states
                        .lock()
                        .await
                        .has_training_to_flush(&runtime, actor, session)
                };
                death_flush_permits_settle(save, releasing, training_left)
            }
            Err(error) => {
                operator_event(&format!("player_death_reconcile_failed reason={error}"));
                false
            }
        }
    }
}
