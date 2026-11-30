//! Read the admitted copy; save-scope refresh reuses the canonical durability reader.

use super::quest_log::{QuestLogObservation, QuestLogSource};
use super::{ComposedFreshAdmission, ExactActorRef, GameSessionId};
use oteryn_gameplay_quests::quest::log::QuestLogFacts;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn queue_quest_progress_notice(
        &self,
        session: GameSessionId,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
    ) -> bool {
        self.qualifies_quest_progress(session, receipt)
            && self.states.server_messages.send_quest_progress(session)
    }

    pub(super) fn publish_quest_commit(
        &self,
        session: GameSessionId,
        outcome: &crate::durability::quest_state::QuestTransitionOutcome,
    ) -> bool {
        if let crate::durability::quest_state::QuestTransitionOutcome::Committed(receipt) = outcome
        {
            self.queue_quest_progress_notice(session, receipt)
        } else {
            false
        }
    }

    pub(super) fn recover_quest_progress_notice(
        &self,
        session: GameSessionId,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
    ) -> bool {
        if !self.qualifies_quest_progress(session, receipt) {
            return false;
        }
        // Receipt recovery runs before the replacement transport joins the hub.
        // Keep the recovered frame on the admitted quest session until it joins.
        if let Ok(mut sessions) = self.states.quest_sessions.lock() {
            if self.states.server_messages.send_quest_progress(session) {
                return true;
            }
            if let Some(entry) = sessions.get_mut(&session) {
                entry.recovered_progress_frames = entry.recovered_progress_frames.saturating_add(1);
                return true;
            }
        }
        false
    }

    fn qualifies_quest_progress(
        &self,
        session: GameSessionId,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
    ) -> bool {
        let Some(content) = self.quest_log_content.as_ref() else {
            return false;
        };
        let sessions = self.states.quest_sessions.lock().ok();
        let facts = sessions
            .as_ref()
            .and_then(|sessions| sessions.get(&session))
            .and_then(|entry| entry.copy.as_ref());
        content.qualifies_progress(
            receipt,
            self.quest_catalogue.as_deref(),
            facts.map(|facts| facts as &dyn QuestLogFacts),
        )
    }

    pub(super) async fn quest_log_observation(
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
            let Ok(Some(epoch)) = self.root.active_world_event_epoch(self.world_id).await else {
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
                let Ok(Some(fence)) = self.current_quest_fence(session).await else {
                    return QuestLogObservation::Unavailable;
                };
                if fence.runtime_scope.world_id() != self.world_id {
                    return QuestLogObservation::Unavailable;
                }
                // Observation reloads only: it must not submit pending quest or XP
                // obligations as the admission/owner-cadence refresh can do.
                let Ok(copy) = self
                    .root
                    .read_character_quest_state(self.character, fence.character_id)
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
            copy: std::sync::Arc::new(copy.clone()),
            version: entry.version,
        })
    }
}

fn quest_reader(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    runtime.player_control_facts(actor, session).is_ok()
        || runtime
            .house_player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
}
