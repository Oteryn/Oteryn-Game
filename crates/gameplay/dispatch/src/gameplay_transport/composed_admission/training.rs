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

    /// DEATH-ML-LOSS-1 (#2193 Codex P1 4306765047): a forced training save whose retained
    /// checkpoint committed while the session's connection, lease or scope generation moved
    /// returns `FencedOut` without applying the receipt, and every replay fails the same
    /// immutable retained fence. When the checkpoint's receipt is durable and the live actor is
    /// still this session's under the current session, scope and owner authority, the receipt is
    /// applied to the live actor: the checkpoint retires, the receipt's build is the actor's
    /// durable training base, and its post-checkpoint training stays pending for the next save,
    /// which prepares under the current fence. Nothing is written. `false` (no retained
    /// checkpoint, no durable receipt, a terminal or moved session, a failed read or a refused
    /// receipt) changes nothing.
    pub(in crate::gameplay_transport) async fn adopt_committed_training_checkpoint(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let Ok((current, _)) = store.current_session_at(session).await else {
            return false;
        };
        if current.session_state() == GameSessionState::Terminal {
            return false;
        }
        let Ok(character) =
            domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
        else {
            return false;
        };
        let retained = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            states
                .get(&runtime, actor, session)
                .and_then(|state| state.pending_training_checkpoint())
                .cloned()
        };
        let Some(retained) = retained else {
            return false;
        };
        let Ok(Some(receipt)) = self
            .root
            .reconcile_character_build(self.character, retained.prepared.request.occurrence)
            .await
        else {
            return false;
        };
        let Ok((fresh, _)) = store.current_session_at(session).await else {
            return false;
        };
        if fresh.session_state() == GameSessionState::Terminal
            || fresh.current_connection_generation() != current.current_connection_generation()
            || fresh.current_character_lease() != current.current_character_lease()
        {
            return false;
        }
        // Use the same revision-writer order as the training save for installation.
        let Ok((_slot, runtime, mut states)) = self.lock_training_turn(character).await else {
            return false;
        };
        let binding = runtime.binding();
        if fresh.current_runtime_scope() != binding.runtime_scope()
            || fresh.current_scope_generation() != binding.scope_generation()
            || runtime.player_control_facts(actor, session).is_err()
            || runtime.owner_fence().is_err()
        {
            return false;
        }
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return false;
        };
        if !state.pending_training_checkpoint().is_some_and(|current| {
            current.fence == retained.fence
                && current.formula_digest == retained.formula_digest
                && current.prepared.request == retained.prepared.request
        }) {
            return false;
        }
        state
            .commit_training_checkpoint(retained.prepared, &receipt)
            .is_ok()
    }
}
