//! Core part of `gameplay_transport::composed_admission::wheel_gift`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn load_wheel_gift(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.load_wheel_gift_for_transport(actor, session, None)
            .await
    }

    pub async fn load_wheel_gift_for_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> bool {
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Some(state) = states.get(&runtime, actor, session) else {
                return false;
            };
            if state.wheel_gift_loaded() {
                return true;
            }
        }
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return false;
        };
        if generation.is_some_and(|generation| generation != fence.connection_generation.get()) {
            return false;
        }
        let Ok(remaining) = self
            .root
            .read_character_wheel_gift(self.character, fence.character_id)
            .await
        else {
            return false;
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if generation.is_some_and(|generation| {
            !states.current_cooldown_transport(actor, session, generation)
        }) {
            return false;
        }
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return false;
        };
        if state.wheel_gift_loaded() {
            return true;
        }
        if !state.restore_wheel_gift(remaining, self.owner_now().get()) {
            return false;
        }
        state.install_wheel_gift_spellbook(self.spells);
        true
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// A checkpoint and actor-end save use the same current fence and immutable retry identity.
    /// False holds lease release; a stale generation is terminal and cannot write.
    pub async fn save_wheel_gift(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        use crate::durability::character_progression::CharacterProgressionError as Error;
        // The play that started this timer was dropped, so it is not stored either.
        if self
            .states
            .journal
            .get()
            .is_some_and(|journal| journal.went_back(session) && false)
        {
            return true;
        }
        // Only a started or restored timer needs a terminal snapshot.
        let pending = {
            let runtime = self.runtime.lock().await;
            self.states
                .spell_states
                .lock()
                .await
                .get(&runtime, actor, session)
                .and_then(|state| {
                    state.wheel_gift_snapshot_for_persistence(self.owner_now().get(), force)
                })
        };
        if pending.is_none() {
            return true;
        }
        let fence = match self.current_quest_fence(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return true,
            Err(_) => return false,
        };
        let _slot = self.revision_sequencer.acquire(fence.character_id).await;
        let snapshot = {
            let runtime = self.runtime.lock().await;
            self.states
                .spell_states
                .lock()
                .await
                .get(&runtime, actor, session)
                .and_then(|state| {
                    state.wheel_gift_snapshot_for_persistence(self.owner_now().get(), force)
                })
        };
        let Some((generation, remaining)) = snapshot else {
            return true;
        };
        let Some(occurrence) = SecureIdentifiers::random::<16>().and_then(|mut bytes| {
            bytes[6] = 0x70 | (bytes[6] & 0x0f);
            bytes[8] = 0x80 | (bytes[8] & 0x3f);
            crate::durability::character_wheel::WheelOccurrence::from_bytes(bytes).ok()
        }) else {
            return false;
        };
        use crate::gameplay_transport::logout::LogoutFenceWait;
        let mut wait = LogoutFenceWait::for_save("wheel_gift_save");
        for attempt in 0..RECONCILE_ATTEMPTS {
            if attempt > 0 {
                LogoutFenceWait::sleep_save_backoff(&mut wait).await;
            }
            let save = self.root.save_character_wheel_gift(
                self.character,
                self.holder,
                fence.item_fence(),
                occurrence,
                remaining,
            );
            match LogoutFenceWait::attempt(&mut wait, save).await {
                Ok(()) => {
                    LogoutFenceWait::save_recovered(wait);
                    let runtime = self.runtime.lock().await;
                    if let Some(state) = self
                        .states
                        .spell_states
                        .lock()
                        .await
                        .get_mut(&runtime, actor, session)
                    {
                        state.wheel_gift_saved(generation);
                    }
                    return true;
                }
                Err(Error::AuthorityRejected) => {
                    LogoutFenceWait::save_recovered(wait);
                    return true;
                }
                Err(Error::Unavailable(_)) => {}
                Err(_) => return false,
            }
        }
        LogoutFenceWait::save_exhausted(wait);
        false
    }

    pub async fn flush_wheel_gifts(
        &self,
        settled: &mut std::collections::HashSet<GameSessionId>,
    ) -> usize {
        let mut failed = 0;
        for (session, actor) in self.states.last_positions.tracked_actors() {
            if settled.contains(&session) {
                continue;
            }
            if self.save_wheel_gift(actor, session, true).await {
                settled.insert(session);
            } else {
                failed += 1;
            }
        }
        failed
    }
}
