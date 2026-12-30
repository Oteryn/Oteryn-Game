//! One global server message per Channel and scheduled trial start.
use super::{ComposedFreshAdmission, PlannedWorldReset, ServerSaveCountdownPass};

impl ServerSaveCountdownPass {
    pub(super) fn publish_trial_notice(
        &mut self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        planned: Option<PlannedWorldReset>,
    ) {
        let Some((due, text)) = planned.and_then(PlannedWorldReset::competitive_notice) else {
            return;
        };
        if self
            .serve_started_unix_ms
            .is_none_or(|started| started > due)
            || self.last_trial_notice.is_some_and(|last| last >= due)
        {
            return;
        }
        // The hub either queues the global warning for the entire live snapshot or
        // refuses it. A full queue can be retried on the next poll of this minute.
        let hub = &owner.states.server_messages;
        let key = format!("competitive-trial:{due}");
        if hub.staff_publish(&key, None, text).is_ok() {
            self.last_trial_notice = Some(due);
            hub.staff_forget(&key);
        }
    }
}
