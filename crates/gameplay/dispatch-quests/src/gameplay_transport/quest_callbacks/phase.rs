//! Advisory phase selection; the existing fenced writer rechecks every storage guard.

use crate::durability::quest_state::QuestCause;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// A retained operation keeps its original callback after an acknowledged durable write
    /// advances personal state but before map publication succeeds. The stored stage names the
    /// next phase by then, so the retry must not read it.
    pub fn retain_pending_step(
        &self,
        selected: &mut Vec<(&Callback, u64)>,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        cause: &QuestCause,
    ) -> bool {
        if let Ok(records) = self.states.quest_callbacks.records.lock()
            && let Some(pending) = records.get(&session)
            && pending.actor == actor
            && pending.expected == entered
            && pending.cause == *cause
        {
            selected
                .retain(|(callback, key)| callback.key == pending.callback && *key == pending.key);
            return true;
        }
        false
    }

    pub fn select_step_phase(
        &self,
        selected: &mut Vec<(&Callback, u64)>,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        cause: &QuestCause,
    ) {
        if selected.len() <= 1
            || selected.iter().enumerate().any(|(index, (left, _))| {
                selected[..index]
                    .iter()
                    .any(|(right, _)| !world_callbacks::phase::exclusive(left, right))
            })
        {
            return;
        }
        if self.retain_pending_step(selected, actor, session, entered, cause) {
            return;
        }
        let Ok(sessions) = self.states.quest_sessions.lock() else {
            selected.clear();
            return;
        };
        let Some(copy) = sessions
            .get(&session)
            .and_then(|session| session.copy.as_ref())
        else {
            selected.clear();
            return;
        };
        selected.retain(|(callback, _)| world_callbacks::phase::matches(callback, copy.tracks()));
    }
}
