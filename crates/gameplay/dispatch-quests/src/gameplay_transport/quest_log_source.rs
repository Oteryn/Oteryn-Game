//! Read the admitted copy; save-scope refresh reuses the canonical durability reader.

use crate::durability::DurabilityError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::QuestStateCopy;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::quest_log::{
    QuestLogObservation, QuestLogSource,
};
use oteryn_gameplay_quests::quest::log::{QuestLogFacts, QuestLogState};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub struct JournalFacts {
    pub copy: QuestStateCopy,
    pub stages: BTreeMap<String, i64>,
    pub completed: Vec<String>,
}

impl QuestLogFacts for JournalFacts {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.stages
            .get(track)
            .copied()
            .or_else(|| self.copy.track_value(track))
    }

    fn quest_state(&self, quest: &str) -> Option<QuestLogState<'_>> {
        if self.completed.iter().any(|key| key == quest) {
            return Some(QuestLogState {
                pinned_content_revision: "",
                completed: true,
            });
        }
        self.copy.quest_state(quest)
    }
}

pub async fn read_journal<T>(
    budget: Option<&AdmissionRetryBudget<'_>>,
    mut read: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    match budget {
        Some(budget) => budget.retry_command_guard(read).await,
        None => read().await,
    }
}

pub fn quest_reader(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    runtime.player_control_facts(actor, session).is_ok()
        || runtime
            .house_player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn refresh_seasonal_journal(&self, actor: ExactActorRef, session: GameSessionId) {
        use crate::durability::world_event::changes::seasonal::Journal;
        let checked_at = Instant::now();
        {
            let Ok(mut sessions) = self.states.quest_sessions.lock() else {
                return;
            };
            let Some(entry) = sessions.get_mut(&session) else {
                return;
            };
            if entry
                .seasons
                .checked_at
                .is_some_and(|at| checked_at.saturating_duration_since(at) < Duration::from_secs(5))
            {
                return;
            }
            entry.seasons.checked_at = Some(checked_at);
        }
        let Ok(Some(fence)) = self.observed_quest_fence(session).await else {
            return;
        };
        let mut stages = BTreeMap::new();
        let mut completed = Vec::new();
        for season in oteryn_gameplay_world_change::owner::seasonal::seasons() {
            let Ok(status) = self
                .root
                .seasonal_journal(
                    self.character,
                    self.holder,
                    fence.item_fence(),
                    season,
                    false,
                )
                .await
            else {
                return;
            };
            if status != Journal::Closed {
                stages.insert(
                    oteryn_gameplay_dispatch_core::gameplay_transport::connection::quest_log::seasonal_track(&season.key),
                    status.stage(),
                );
            }
            if status == Journal::Claimed {
                completed.push(season.quest.clone());
            }
        }
        if !quest_reader(&*self.runtime.lock().await, actor, session) {
            return;
        }
        let Ok(mut sessions) = self.states.quest_sessions.lock() else {
            return;
        };
        let Some(entry) = sessions.get_mut(&session) else {
            return;
        };
        if entry.seasons.checked_at == Some(checked_at)
            && (entry.seasons.stages != stages || entry.seasons.completed != completed)
            && let Some(next) = entry.version.checked_add(1)
        {
            entry.seasons.stages = stages;
            entry.seasons.completed = completed;
            entry.version = next;
        }
    }

    // A replacement connection snapshots the new copy, so its first refresh cannot
    // detect the transition that committed while the original reply was lost.
    pub fn recover_quest_progress_notice(
        &self,
        session: GameSessionId,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
    ) {
        if let Some(content) = self.quest_log_content.as_ref()
            && let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
            && content.receipt_progressed(entry.copy.as_ref(), receipt)
        {
            entry.seasons.recovered_notice = true;
        }
    }

    pub async fn quest_tracker_preference(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        mission_tracking: bool,
        selection: Option<Vec<crate::durability::quest_tracker::QuestTrackerEntry>>,
    ) -> Result<
        Option<Vec<crate::durability::quest_tracker::QuestTrackerEntry>>,
        crate::durability::DurabilityError,
    > {
        let Some(fence) = admitted.item_fence.filter(|fence| {
            fence.game_session_id == admitted.game_session_id
                && fence.connection_generation.get() == admitted.continuity.connection_generation
        }) else {
            return Ok(None);
        };
        let Ok(permit) = self.host.spell_lane_permit().await else {
            return Ok(None);
        };
        self.root
            .quest_tracker(
                self.character,
                self.holder,
                fence,
                mission_tracking,
                selection,
                Some(permit),
            )
            .await
    }

    pub async fn quest_log_observation(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        since: Option<u64>,
    ) -> QuestLogObservation {
        let world = {
            let runtime = self.runtime.lock().await;
            if !quest_reader(&runtime, actor, session) {
                return QuestLogObservation::Unavailable;
            }
            runtime.binding().runtime_scope().world_id()
        };
        let Some(content) = self.quest_log_content.as_ref() else {
            return QuestLogObservation::Unavailable;
        };
        self.refresh_seasonal_journal(actor, session).await;
        let scoped = {
            let Ok(sessions) = self.states.quest_sessions.lock() else {
                return QuestLogObservation::Unavailable;
            };
            sessions
                .get(&session)
                .and_then(|entry| entry.copy.as_ref())
                .is_some_and(|copy| copy.has_save_event_scope())
        };
        if scoped {
            // Foreground snapshots wait for the holder. Periodic polling can try again next tick.
            let budget = since
                .is_none()
                .then(|| AdmissionRetryBudget::for_command(self.root));
            let Ok(Some(epoch)) = read_journal(budget.as_ref(), async || {
                self.root.active_world_event_epoch(self.world_id).await
            })
            .await
            else {
                return QuestLogObservation::Unavailable;
            };
            let refresh_version = {
                let Ok(sessions) = self.states.quest_sessions.lock() else {
                    return QuestLogObservation::Unavailable;
                };
                let Some(entry) = sessions.get(&session) else {
                    return QuestLogObservation::Unavailable;
                };
                let Some(copy) = entry.copy.as_ref() else {
                    return QuestLogObservation::Unavailable;
                };
                copy.save_event_scope_needs_refresh(Some(epoch))
                    .then_some(entry.version)
            };
            if let Some(version) = refresh_version {
                let Ok(Some(fence)) = read_journal(budget.as_ref(), async || {
                    self.current_quest_fence_durable(session).await
                })
                .await
                else {
                    return QuestLogObservation::Unavailable;
                };
                if fence.runtime_scope.world_id() != self.world_id {
                    return QuestLogObservation::Unavailable;
                }
                // Observation reloads only: it must not submit pending quest or XP
                // obligations as the admission/owner-cadence refresh can do.
                let Ok(copy) = read_journal(budget.as_ref(), async || {
                    self.root
                        .read_character_quest_state(self.character, fence.character_id)
                        .await
                        .map_err(|error| match error {
                            CharacterProgressionError::Unavailable(error) => error,
                            _ => DurabilityError::CommitRejected,
                        })
                })
                .await
                else {
                    return QuestLogObservation::Unavailable;
                };
                if !quest_reader(&*self.runtime.lock().await, actor, session) {
                    return QuestLogObservation::Unavailable;
                }
                let Ok(mut sessions) = self.states.quest_sessions.lock() else {
                    return QuestLogObservation::Unavailable;
                };
                let Some(entry) = sessions.get_mut(&session) else {
                    return QuestLogObservation::Unavailable;
                };
                // Do not replace an intervening receipt or admission refresh.
                if entry.version != version {
                    return QuestLogObservation::Unavailable;
                }
                let Some(next) = entry.version.checked_add(1) else {
                    return QuestLogObservation::Unavailable;
                };
                entry.copy = Some(copy);
                entry.version = next;
            }
            if !quest_reader(&*self.runtime.lock().await, actor, session) {
                return QuestLogObservation::Unavailable;
            }
        }
        let Ok(sessions) = self.states.quest_sessions.lock() else {
            return QuestLogObservation::Unavailable;
        };
        let Some(entry) = sessions.get(&session) else {
            return QuestLogObservation::Unavailable;
        };
        let Some(copy) = entry.copy.as_ref() else {
            return QuestLogObservation::Unavailable;
        };
        if since == Some(entry.version) {
            return QuestLogObservation::Unchanged;
        }
        QuestLogObservation::Changed(QuestLogSource {
            map_marks: if entry.map_marks_world == Some(world) {
                entry
                    .map_marks
                    .iter()
                    .cloned()
                    .map(|mut mark| {
                        mark.floor = mark.floor.saturating_abs();
                        mark
                    })
                    .collect()
            } else {
                Vec::new()
            },
            content: content.clone(),
            copy: std::sync::Arc::new(JournalFacts {
                copy: copy.clone(),
                stages: entry.seasons.stages.clone(),
                completed: entry.seasons.completed.clone(),
            }),
            version: entry.version,
        })
    }
}
