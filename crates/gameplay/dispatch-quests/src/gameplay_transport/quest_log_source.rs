//! Read the admitted copy; save-scope refresh reuses the canonical durability reader.

use crate::durability::DurabilityError;
use crate::durability::quest_state::QuestStateCopy;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_quests::quest::log::{QuestLogFacts, QuestLogState};
use std::collections::BTreeMap;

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
