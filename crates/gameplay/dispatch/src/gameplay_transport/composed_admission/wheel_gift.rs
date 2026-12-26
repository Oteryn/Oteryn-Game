use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A checkpoint and actor-end save use the same current fence and immutable retry identity.
    /// False holds lease release; a stale generation is terminal and cannot write.
    pub(in crate::gameplay_transport) async fn save_wheel_gift(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        use crate::durability::character_progression::CharacterProgressionError as Error;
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

    pub(in crate::gameplay_transport) async fn flush_wheel_gifts(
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
