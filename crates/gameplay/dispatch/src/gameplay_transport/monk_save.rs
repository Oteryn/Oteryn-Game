//! The actor-end save of monk Harmony and the remaining forced Serene time
//! (`OTERYN_PLAYER_SPELL_CAST_WIRE_AND_VITALS_CONTRACT_CANDIDATE_V1` §8.2, SPELL-D8 save point 1).
//!
//! Before the Character lease is released, the Channel owner writes the actor's live values with
//! `commit_character_monk_state_save`, fenced by the current durable GameSession that owns the
//! actor. The write must commit or be fenced out before the release; while its outcome is unknown
//! the release waits. It advances the CharacterRevision, so it runs in the Character's revision
//! slot (CHAR-REV-SEQ-1); the runtime lock is taken only briefly, inside the slot, to read the
//! values, and never across the slot wait or the durable write.

use std::collections::HashSet;

use oteryn_simulation_determinism::SemanticTimeMicros;

use super::connection::AdmittedSession;
use super::logout::LogoutFenceWait;
use super::{
    AdmissionRetryBudget, ComposedFreshAdmission, RECONCILE_ATTEMPTS, RECONCILE_BACKOFF,
    SecureIdentifiers,
};
use crate::domain::CharacterId;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::monk_state::{
    DurableMonkState, MonkStateSaveOccurrence, MonkStateSaveOutcome, MonkStateSaveRequest,
};
use crate::foundation::{ExactActorRef, GameSessionId, GameSessionState};

/// The result of the actor-end save; only `Unknown` holds the lease release back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MonkSave {
    /// Nothing to save: the actor has no spell state or is not a monk.
    NotApplicable,
    /// The values are durable: committed, already committed, or already stored.
    Saved,
    /// The current authority refused the write, which wrote nothing (§8.2: a write whose fence
    /// is stale writes nothing), or a death's respawn is pending and its zeros stand.
    FencedOut,
    /// The outcome could not be proven; the release must wait.
    Unknown,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The owner time of the Channel runtime (spell cast §2): process-local and monotonic.
    pub(super) fn owner_now(&self) -> SemanticTimeMicros {
        #[cfg(test)]
        {
            let fixed = self
                .states
                .test_owner_time
                .load(std::sync::atomic::Ordering::Relaxed);
            if fixed != 0 {
                return SemanticTimeMicros::from_micros(fixed - 1);
            }
        }
        let elapsed = self.clock_origin.elapsed();
        #[cfg(feature = "qualification-clock")]
        let elapsed = elapsed.saturating_add(std::time::Duration::from_millis(
            crate::world_clock::qualification_offset_ms(),
        ));
        SemanticTimeMicros::from_micros(u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX))
    }

    /// The durable monk values a new runtime actor of `character_id` loads (§8.2). `None` when
    /// they cannot be read or are corrupt: the actor then fails closed.
    pub(super) async fn load_monk_state(&self, character_id: CharacterId) -> Option<(u8, u64)> {
        let state = self
            .root
            .read_character_monk_state(self.character, character_id)
            .await
            .ok()?;
        Some((state.harmony(), state.serene_forced_remaining_micros()))
    }

    /// Save point 1 of §8.2 for the ending actor of `admitted`. Each attempt reads the current
    /// fence from the durable GameSession and the Character root and issues a fresh occurrence.
    /// A lost response is reconciled by its occurrence before another attempt, so a committed
    /// save is never mistaken for a failed one.
    pub(super) async fn save_monk_state(
        &self,
        admitted: &AdmittedSession,
        actor: ExactActorRef,
    ) -> MonkSave {
        self.save_monk_state_of(admitted.game_session_id, actor)
            .await
    }

    /// OPS-SAVE-1: the shutdown flush of the monk values of every tracked live actor, before
    /// readiness is withdrawn and the sessions are fenced out. It is the same fenced, slot-run
    /// save as the actor-end one, so a session ended meanwhile writes nothing. Actors without
    /// monk state are skipped without a durable read. Returns the number of unproven saves,
    /// which the caller retries; sessions in `settled` are skipped.
    pub(super) async fn flush_monk_states(&self, settled: &mut HashSet<GameSessionId>) -> usize {
        let mut failed = 0;
        for (session, actor) in self.states.last_positions.tracked_actors() {
            if settled.contains(&session) || !self.is_monk(session, actor).await {
                continue;
            }
            // One save at a time: the durability root has a single holder, so concurrent saves
            // would only fight for it. A save that is proven stays settled across the retries.
            if self.save_monk_state_of(session, actor).await == MonkSave::Unknown {
                failed += 1;
            } else {
                settled.insert(session);
            }
        }
        failed
    }
    /// Whether `actor` of `session` holds monk state now (a cheap in-memory read).
    async fn is_monk(&self, session: GameSessionId, actor: ExactActorRef) -> bool {
        let runtime = self.runtime.lock().await;
        self.states
            .spell_states
            .lock()
            .await
            .monk_save_values(&runtime, actor, session, self.owner_now())
            .is_some()
    }

    async fn save_monk_state_of(&self, session: GameSessionId, actor: ExactActorRef) -> MonkSave {
        #[cfg(test)]
        postgres_tests::record_save_attempt();
        let mut wait = LogoutFenceWait::for_save("monk_save");
        for attempt in 0..RECONCILE_ATTEMPTS {
            if attempt > 0 {
                LogoutFenceWait::sleep_save_backoff(&mut wait).await;
            }
            let fence =
                match LogoutFenceWait::attempt(&mut wait, self.current_monk_fence(session)).await {
                    Ok(Some(fence)) => fence,
                    // The session no longer owns the actor: any write would be fenced out.
                    Ok(None) => {
                        LogoutFenceWait::save_recovered(wait);
                        return MonkSave::FencedOut;
                    }
                    Err(()) => {
                         LogoutFenceWait::save_exhausted(wait);
                         return MonkSave::Unknown;
                     }
                };
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let values = {
                let runtime = self.runtime.lock().await;
                self.states.spell_states.lock().await.monk_save_values(
                    &runtime,
                    actor,
                    session,
                    self.owner_now(),
                )
            };
            let Some((harmony, micros)) = values else {
                LogoutFenceWait::save_recovered(wait);
                return MonkSave::NotApplicable;
            };
            let Ok(state) = DurableMonkState::new(harmony, micros) else {
                return MonkSave::Unknown;
            };
            let Some(occurrence) = SecureIdentifiers::random::<16>().and_then(|mut bytes| {
                bytes[6] = 0x70 | (bytes[6] & 0x0f);
                bytes[8] = 0x80 | (bytes[8] & 0x3f);
                MonkStateSaveOccurrence::from_bytes(bytes).ok()
            }) else {
                continue;
            };
            let request = MonkStateSaveRequest { occurrence, state };
            match LogoutFenceWait::observe(
                &mut wait,
                slot.commit_monk_state_save(self.root, self.character, self.holder, fence, request),
            )
            .await
            {
                Ok(
                    MonkStateSaveOutcome::Committed(_)
                    | MonkStateSaveOutcome::AlreadyCommitted(_)
                    | MonkStateSaveOutcome::Unchanged,
                ) => {
                    LogoutFenceWait::save_recovered(wait);
                    return MonkSave::Saved;
                }
                Err(
                    CharacterProgressionError::AuthorityRejected
                    | CharacterProgressionError::RespawnPending,
                ) => {
                    LogoutFenceWait::save_recovered(wait);
                    return MonkSave::FencedOut;
                }
                // Under the slot only a writer that bypassed the sequencer moves the revision:
                // the save's binding includes it, so it fails closed (the slot reports the
                // defect) and is not retried at another revision.
                Err(CharacterProgressionError::CharacterRevisionMismatch) => {
                    return MonkSave::Unknown;
                }
                Err(CharacterProgressionError::Unavailable(_)) => {
                    let reconcile = self
                        .root
                        .reconcile_character_monk_state_save(self.character, occurrence);
                    if let Ok(Some(_)) = LogoutFenceWait::observe(&mut wait, reconcile).await {
                        LogoutFenceWait::save_recovered(wait);
                        return MonkSave::Saved;
                    }
                }
                Err(_) => return MonkSave::Unknown,
            }
        }
        LogoutFenceWait::save_exhausted(wait);
        MonkSave::Unknown
    }

    /// The gameplay fence of the session that owns the actor, from current durable reads. Its
    /// expected revision is replaced by the revision slot's cursor at commit.
    /// `Ok(None)` when that session is terminal; `Err` when a read failed.
    pub(super) async fn current_monk_fence(
        &self,
        session_id: GameSessionId,
    ) -> Result<Option<CurrentCharacterGameplayFence>, ()> {
        use crate::durability::{DurabilityError, character_authority::CharacterAuthorityError};
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let budget = AdmissionRetryBudget::for_root(&session_id, self.root);
        let (session, _) = budget
            .retry_durability("monk_save_session", || store.current_session_at(session_id))
            .await
            .map_err(|_| ())?;
        if session.session_state() == GameSessionState::Terminal {
            return Ok(None);
        }
        let character_id =
            CharacterId::from_bytes(*session.commit().character_id().as_bytes()).map_err(|_| ())?;
        let record = budget
            .retry_holder_with_future(
                || {
                    self.root
                        .read_current_character(self.character, character_id)
                },
                |error| {
                    matches!(
                        error,
                        CharacterAuthorityError::Unavailable(DurabilityError::RootUnavailable)
                    )
                },
            )
            .await
            .map_err(|_| ())?;
        Ok(Some(CurrentCharacterGameplayFence {
            character_id,
            game_session_id: session_id,
            connection_generation: session.current_connection_generation(),
            character_lease_generation: session.current_character_lease().generation(),
            runtime_scope: session.current_runtime_scope(),
            scope_ownership_generation: session.current_scope_generation(),
            expected_character_revision: record.revision,
        }))
    }
}

#[cfg(test)]
#[path = "monk_save_postgres_tests.rs"]
pub(super) mod postgres_tests;

/// A scoped simulation clock, shared by cloned owners but isolated by Channel
/// state. Real I/O, SQL deadlines and movement pacing retain their real clocks.
#[cfg(test)]
pub(super) struct TestOwnerClock {
    states: std::sync::Arc<super::channel_states::ChannelSessionStates>,
    previous: u64,
}
#[cfg(test)]
impl Drop for TestOwnerClock {
    fn drop(&mut self) {
        self.states
            .test_owner_time
            .store(self.previous, std::sync::atomic::Ordering::Relaxed);
    }
}
#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn freeze_owner_clock_for_test(&self) -> TestOwnerClock {
        let value = self.owner_now().get().saturating_add(1);
        let previous = self
            .states
            .test_owner_time
            .swap(value, std::sync::atomic::Ordering::Relaxed);
        TestOwnerClock {
            states: self.states.clone(),
            previous,
        }
    }
}
