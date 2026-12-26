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
use super::{ComposedFreshAdmission, RECONCILE_ATTEMPTS, SecureIdentifiers};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::monk_state::{
    DurableMonkState, MonkStateSaveOccurrence, MonkStateSaveOutcome, MonkStateSaveRequest,
};
use crate::foundation::{ExactActorRef, GameSessionId};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monk_save::owner_time;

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

/// The stored monk values a new runtime actor of `vocation` starts with. A Dawnport trial can
/// leave the monk vocation after a logout saved Harmony; those values mean nothing to the new
/// vocation, so it starts without them instead of being refused at every later login.
pub(super) const fn monk_values_of(
    vocation: crate::spell::Vocation,
    stored: (u8, u64),
) -> (u8, u64) {
    match vocation {
        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk => stored,
        _ => (0, 0),
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn owner_now(&self) -> SemanticTimeMicros {
        self.owners.owner_now()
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

    async fn save_monk_state_of(&self, session: GameSessionId, actor: ExactActorRef) -> MonkSave {
        #[cfg(test)]
        test_hooks::record_save_attempt();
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
                    Err(()) => continue,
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
}

#[cfg(test)]
#[path = "monk_save_postgres_tests.rs"]
pub(super) mod postgres_tests;

#[cfg(test)]
#[path = "monk_save_test_hooks.rs"]
pub(super) mod test_hooks;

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
