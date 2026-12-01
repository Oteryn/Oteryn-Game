//! Resolve the authored remote object under the same Channel owner as the offering.
use super::*;

impl PendingCallbacks {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn reserved_target_for_test(
        &self,
        session: GameSessionId,
    ) -> Option<u64> {
        self.records.lock().ok()?.get(&session)?.projection_target
    }

    /// An uncertain durable commit reserves both objects until its original cause settles.
    pub(in crate::gameplay_transport) fn source_target_available(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        cause: &QuestCause,
        key: u64,
        target: u64,
    ) -> bool {
        self.records.lock().is_ok_and(|records| {
            !records.values().any(|pending| {
                !(pending.actor == actor && pending.session == session && pending.cause == *cause)
                    && (pending.key == key
                        || pending.key == target
                        || pending
                            .projection_target
                            .is_some_and(|other| other == key || other == target))
            })
        })
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Choose disjoint source trials only as advice; SQL rechecks their full snapshot.
    pub(super) async fn select_source_phase(
        &self,
        selected: &mut Vec<&Callback>,
        actor: ExactActorRef,
        command: &UseCommand,
    ) {
        if selected.len() <= 1
            || selected
                .iter()
                .any(|c| c.effects.target_transform.is_none())
            || selected.iter().enumerate().any(|(i, a)| {
                selected[..i]
                    .iter()
                    .any(|b| !world_callbacks::phase::exclusive(a, b))
            })
        {
            return;
        }
        let Ok(id) = CommandId::new(command.command_id) else {
            selected.clear();
            return;
        };
        let cause = QuestCause::Use(CommandRef::new(command.game_session_id, id));
        if let Ok(records) = self.states.quest_callbacks.records.lock()
            && let Some(pending) = records.get(&command.game_session_id)
            && pending.actor == actor
            && pending.cause == cause
        {
            selected.retain(|callback| callback.key == pending.callback);
            return;
        }
        self.refresh_quest_session(command.game_session_id, true)
            .await;
        let Ok(sessions) = self.states.quest_sessions.lock() else {
            selected.clear();
            return;
        };
        let Some(copy) = sessions
            .get(&command.game_session_id)
            .and_then(|s| s.copy.as_ref())
        else {
            selected.clear();
            return;
        };
        selected.retain(|callback| {
            callback.storage.iter().all(|guard| {
                copy.tracks()
                    .get(&guard.track)
                    .copied()
                    .or_else(|| {
                        self.quest_catalogue
                            .as_ref()?
                            .track(&guard.track)
                            .map(|t| t.initial)
                    })
                    .is_some_and(|value| (guard.minimum..=guard.maximum).contains(&value))
            })
        });
    }
}
