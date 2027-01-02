//! Core part of `gameplay_transport::quest_callbacks::source_transforms`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl PendingCallbacks {
    #[cfg(any(test, feature = "test-support"))]
    pub fn reserved_target_for_test(&self, session: GameSessionId) -> Option<u64> {
        self.records.lock().ok()?.get(&session)?.projection_target
    }

    pub fn release_unstaged_encounter(&self, session: GameSessionId) {
        if let Ok(mut records) = self.records.lock()
            && records
                .get(&session)
                .is_some_and(|record| record.participants.is_empty())
        {
            records.remove(&session);
        }
    }

    /// An uncertain durable commit reserves both objects until its original cause settles.
    pub fn source_target_available(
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
