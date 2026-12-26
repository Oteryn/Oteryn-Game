//! Quest admission/refresh orchestration; existing durability owners serialize every write.

use super::{
    ComposedFreshAdmission, GameSessionId, QUEST_OBLIGATION_RETRY, QUEST_UNREAD_RETRY,
    operator_event,
};

/// One admitted session's quest state (QUEST-STATE-0 §5.4, §7).
#[derive(Debug)]
pub struct QuestSession {
    pub map_marks_world: Option<crate::foundation::WorldId>,
    pub map_marks: Vec<oteryn_protocol_oteryn::quest_log::QuestMapMark>,
    /// `None`: the load failed or exceeded a bound; quest actions fail closed.
    pub copy: Option<crate::durability::quest_state::QuestStateCopy>,
    /// Whether this session already reported an absent progression binding.
    pub experience_deferred: bool,
    /// Monotonic copy revision, consumed by the journal connection.
    pub version: u64,
    /// When the pending obligations may be requested again after a failed attempt.
    pub retry_at: Option<std::time::Instant>,
    pub(super) seasons: super::quest_log_source::SeasonalJournal,
}

impl QuestSession {
    fn replace_copy(&mut self, mut copy: Option<crate::durability::quest_state::QuestStateCopy>) {
        if let (Some(next), Some(previous)) = (&mut copy, &self.copy) {
            next.retain_arena_journal(previous);
        }
        // Exhaustion fails this session closed; never reuse an observed version.
        self.copy = self.version.checked_add(1).and_then(|version| {
            self.version = version;
            copy
        });
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn reload_quest_copy(&self, session: GameSessionId) {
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
    pub(super) async fn restore_quest_copy(&self, session: GameSessionId) {
        let gap = self.states.quest_sessions.lock().is_ok_and(|sessions| {
            let copy = sessions.get(&session).and_then(|entry| entry.copy.as_ref());
            copy.is_some_and(|copy| copy.character_revision().is_none())
        });
        if gap {
            self.reload_quest_copy(session).await;
        }
    }

    /// Reload the quest copy of `session` from the store and request its pending obligations
    /// again. An attempt without an outcome is tried again after [`QUEST_OBLIGATION_RETRY`] on the
    /// owner cadence, a load that a busy database did not answer after [`QUEST_UNREAD_RETRY`]: the
    /// copy of the session stays meanwhile. `insert` is false for a refresh of a
    /// session that may have ended meanwhile: it then updates only a session still present.
    pub(super) async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        self.refresh_quest_session_with(session, insert, insert)
            .await;
    }

    /// [`Self::refresh_quest_session`] of a session that may have consumed a Makeshift outfit
    /// without its quest transition (the retry cadence, a Makeshift use): it also reads the
    /// consume receipts while a Makeshift transition is still owed.
    pub(super) async fn recover_quest_session(&self, session: GameSessionId) {
        self.refresh_quest_session_with(session, false, true).await;
    }

    async fn refresh_quest_session_with(
        &self,
        session: GameSessionId,
        insert: bool,
        makeshift_recovery: bool,
    ) {
        let mut deferred = false;
        let mut unread = false;
        // Every durable step below proves the fence again under its own locks.
        let fence = self.observed_quest_fence(session).await.map_err(|_| ());
        #[cfg(test)]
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
                    // The marks already shown stay until a read replaces them.
                    Err(_) => retry = true,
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
        let backoff = if unread {
            QUEST_UNREAD_RETRY
        } else {
            QUEST_OBLIGATION_RETRY
        };
        let retry_at = retry.then(|| std::time::Instant::now() + backoff);
        let mut log_deferred = false;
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
    }

    /// [`Self::current_quest_fence`] for an admission step: a failed read (such as a busy
    /// holder) is retried under `budget` (NODEBOOT-1).
    pub(super) async fn current_quest_fence_within(
        &self,
        budget: &super::AdmissionRetryBudget<'_>,
        session: GameSessionId,
    ) -> Result<Option<crate::durability::character_progression::CurrentCharacterGameplayFence>, ()>
    {
        budget
            .retry_unavailable(async || {
                self.current_quest_fence(session)
                    .await
                    .map_err(|()| super::AdmissionRefusal::Unavailable)
            })
            .await
            .map_err(|_| ())
    }

    /// The gameplay fence of `session` from current durable reads; its expected revision is
    /// replaced by the revision slot's cursor at commit. `Ok(None)` when the session is proven
    /// terminal or absent; `Err` when a read failed, which proves nothing.
    pub(super) async fn current_quest_fence(
        &self,
        session: GameSessionId,
    ) -> Result<Option<crate::durability::character_progression::CurrentCharacterGameplayFence>, ()>
    {
        self.current_quest_fence_durable(session)
            .await
            .map_err(|_| ())
    }

    /// The same fence as of one snapshot, for a projection that writes nothing.
    pub(super) async fn observed_quest_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        crate::durability::DurabilityError,
    > {
        self.root
            .observe_current_gameplay_fence(self.character, session, true)
            .await
            .map_err(quest_fence_error)
    }

    /// Preserve the acquisition error for command callers that retry only a busy holder.
    pub(super) async fn current_quest_fence_durable(
        &self,
        session: GameSessionId,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        crate::durability::DurabilityError,
    > {
        self.root
            .read_current_gameplay_fence(self.character, session)
            .await
            .map_err(quest_fence_error)
    }
}

fn quest_fence_error(
    error: crate::durability::character_authority::CharacterAuthorityError,
) -> crate::durability::DurabilityError {
    use crate::durability::{DurabilityError, character_authority::CharacterAuthorityError};
    match error {
        CharacterAuthorityError::Unavailable(error) => error,
        CharacterAuthorityError::Rejected
        | CharacterAuthorityError::Conflict
        | CharacterAuthorityError::NameUnavailable => DurabilityError::CommitRejected,
    }
}

#[cfg(test)]
#[path = "quest_admission_pause_tests.rs"]
pub(super) mod test_pause;
