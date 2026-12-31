//! Quest admission/refresh orchestration; existing durability owners serialize every write.

use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::QUEST_OBLIGATION_RETRY;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_admission::QuestSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::{QUEST_UNREAD_RETRY, operator_event};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn reload_quest_copy(&self, session: GameSessionId) {
        let Some(version) = self
            .states
            .quest_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).map(|entry| entry.version))
        else {
            return;
        };
        let copy = match self.current_quest_fence(session).await {
            Ok(Some(fence)) => self
                .root
                .read_character_quest_state(self.character, fence.character_id)
                .await
                .map(Some)
                .map_err(|_| ()),
            Ok(None) => Ok(None),
            Err(()) => Err(()),
        };
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
            && entry.version == version
        {
            match copy {
                Ok(copy) => entry.replace_copy(copy),
                Err(()) => {
                    entry
                        .retry_at
                        .get_or_insert_with(|| std::time::Instant::now() + QUEST_OBLIGATION_RETRY);
                }
            }
        }
    }

    /// Reload the quest copy of `session` if a quest step was applied to it over a gap. Such a copy
    /// names no revision and serves no death (`QuestStateCopy::apply`).
    pub async fn restore_quest_copy(&self, session: GameSessionId) {
        let gap = self.states.quest_sessions.lock().is_ok_and(|sessions| {
            let copy = sessions.get(&session).and_then(|entry| entry.copy.as_ref());
            copy.is_some_and(|copy| copy.character_revision().is_none())
        });
        if gap {
            self.reload_quest_copy(session).await;
        }
    }

    /// [`Self::current_quest_fence`] for an admission step: a failed read (such as a busy
    /// holder) is retried under `budget` (NODEBOOT-1).
    #[allow(clippy::result_unit_err)]
    pub async fn current_quest_fence_within(
        &self,
        budget: &oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget<'_>,
        session: GameSessionId,
    ) -> Result<Option<crate::durability::character_progression::CurrentCharacterGameplayFence>, ()>
    {
        budget
            .retry_unavailable(async || {
                self.current_quest_fence(session)
                    .await
                    .map_err(|()| oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
            })
            .await
            .map_err(|_| ())
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "quest_admission_pause_tests.rs"]
pub mod test_pause;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Reload the quest copy of `session` from the store and request its pending obligations
    /// again. An attempt without an outcome is tried again after [`QUEST_OBLIGATION_RETRY`] on the
    /// owner cadence, a load that a busy database did not answer after [`QUEST_UNREAD_RETRY`]: the
    /// copy of the session stays meanwhile. `insert` is false for a refresh of a
    /// session that may have ended meanwhile: it then updates only a session still present.
    pub async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        self.refresh_quest_session_with(session, insert, insert)
            .await;
    }

    /// [`Self::refresh_quest_session`] of a session that may have consumed a Makeshift outfit
    /// without its quest transition (the retry cadence, a Makeshift use): it also reads the
    /// consume receipts while a Makeshift transition is still owed.
    pub async fn recover_quest_session(&self, session: GameSessionId) {
        self.refresh_quest_session_with(session, false, true).await;
    }

    pub(crate) async fn refresh_quest_session_with(
        &self,
        session: GameSessionId,
        insert: bool,
        makeshift_recovery: bool,
    ) -> bool {
        let mut deferred = false;
        let mut unread = false;
        let mut marks_unread = false;
        // Every durable step below proves the fence again under its own locks.
        let fence = self.observed_quest_fence(session).await.map_err(|_| ());
        #[cfg(any(test, feature = "test-support"))]
        test_pause::after_fence().await;
        let mut map_marks = None;
        let mut map_marks_world = None;
        let (copy, retry) = match fence {
            Ok(Some(fence)) => {
                // Every owner refresh holds this future, so the durable calls stay on the heap.
                let mut admission = Box::pin(
                    crate::durability::quest_state::admit_character_quest_state_with(
                        &self.revision_sequencer,
                        self.root,
                        self.character,
                        self.holder,
                        fence,
                        self.quest_catalogue.as_ref(),
                        &self.premium_coordinator,
                        makeshift_recovery,
                    ),
                )
                .await;
                let mut retry = admission.retry || admission.copy.is_none();
                unread = admission.unread;
                if let Some(copy) = admission.copy.as_mut() {
                    if let Some(binding) = self.progression_binding(session) {
                        let attempted_experience = !copy.xp_obligations().is_empty();
                        retry |= Box::pin(
                            crate::durability::quest_state::request_pending_quest_experience(
                                &self.revision_sequencer,
                                self.root,
                                self.character,
                                self.holder,
                                fence,
                                &binding.policy,
                                copy,
                            ),
                        )
                        .await;
                        if attempted_experience {
                            // The XP owner may have committed before an acknowledgement
                            // was lost. LEVELUP-LIVE-1 reads committed facts and retries;
                            // the quest path never invents live levels or vital maxima.
                            self.states.level_refresh.mark([fence.character_id]);
                        }
                    } else {
                        deferred = true;
                    }
                }
                map_marks_world = Some(fence.runtime_scope.world_id());
                match Box::pin(self.root.read_character_quest_map_marks(
                    self.character,
                    self.holder,
                    fence,
                ))
                .await
                {
                    Ok(snapshot) => {
                        map_marks = Some(
                            snapshot
                                .marks
                                .into_iter()
                                .map(|m| oteryn_protocol_oteryn::quest_log::QuestMapMark {
                                    x: m.marker.position.x,
                                    y: m.marker.position.y,
                                    floor: m.marker.position.floor,
                                    text: m.marker.text,
                                })
                                .collect(),
                        );
                    }
                    // A rejected fence proves this session is no longer current
                    // (replaced or ended); the current session reads its own marks.
                    Err(crate::durability::character_progression::CharacterProgressionError::AuthorityRejected) => {}
                    // The marks already shown stay until a read replaces them. Another commit of
                    // the Character or a busy database says nothing about them: ask again soon.
                    Err(error) => {
                        use crate::durability::character_progression::CharacterProgressionError as Refusal;
                        marks_unread = match error {
                            Refusal::CharacterRevisionMismatch => true,
                            Refusal::Unavailable(error) => error.permanent_reason().is_none(),
                            _ => false,
                        };
                        retry = true;
                    }
                }
                ((!unread).then_some(admission.copy), retry)
            }
            // A proven terminal session: no quest action and nothing to retry.
            Ok(None) => (Some(None), false),
            // A failed read proves nothing: keep the current copy and try again.
            Err(()) => {
                unread = true;
                (None, true)
            }
        };
        let backoff = if unread || marks_unread {
            QUEST_UNREAD_RETRY
        } else {
            QUEST_OBLIGATION_RETRY
        };
        let retry_at = retry.then(|| std::time::Instant::now() + backoff);
        let mut log_deferred = false;
        let mut fresh = false;
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && (insert || sessions.contains_key(&session))
        {
            let entry = sessions.entry(session).or_insert(QuestSession {
                seasons: Default::default(),
                copy: None,
                map_marks: Vec::new(),
                map_marks_world: None,
                retry_at: None,
                experience_deferred: false,
                version: 0,
            });
            if let Some(marks) = map_marks {
                entry.map_marks = marks;
                entry.map_marks_world = map_marks_world;
            }
            if let Some(copy) = copy {
                entry.replace_copy(copy);
                fresh = entry.copy.is_some();
            }
            entry.retry_at = match (entry.retry_at, retry_at) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            if deferred && !entry.experience_deferred {
                entry.experience_deferred = true;
                log_deferred = true;
            }
        }
        if log_deferred {
            operator_event("quest_experience_deferred reason=no_progression_binding");
        }
        Box::pin(self.refresh_grizzly_kill_snapshot(session)).await;
        let _ = Box::pin(self.bounty_talisman_for_session(session)).await;
        Box::pin(self.refresh_native_objective_snapshot(session)).await;
        let disguise_retry = Box::pin(self.refresh_quest_disguise(session)).await;
        if (Box::pin(self.refresh_quest_guardians(session)).await || disguise_retry)
            && let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            let retry = std::time::Instant::now() + std::time::Duration::from_secs(5);
            entry.retry_at = Some(entry.retry_at.map_or(retry, |existing| existing.min(retry)));
        }
        fresh
    }
}
