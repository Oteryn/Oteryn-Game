//! Core part of `gameplay_transport::house_transfer::session_views`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::house_query::host::AdmissionRefusal;
use super::super::house_query::host::QUEST_OBLIGATION_RETRY;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    /// Run before COMMIT while the parent holds the current runtime lock.
    /// Proficiency's native checkpoint creator takes that same lock, so an
    /// unresolved original fence cannot appear between this gate and handoff.
    pub fn house_session_views_ready(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> bool {
        source != destination
            && self.states.proficiencies.lock().is_ok_and(|states| {
                !states.contains_key(&destination)
                    && !states
                        .get(&source)
                        .is_some_and(|state| state.checkpoint.is_some())
            })
            && self.states.chat.house_transfer_ready(source, destination)
            && self
                .states
                .npc_conversations
                .house_transfer_ready(source, destination)
    }

    /// A surviving deadline is kept exactly. A cold read-only House recovery
    /// has no process clock to restore; only the next genuine Channel session
    /// may schedule the existing obligation owner for its still-pending data.
    pub fn rearm_channel_quest_observations(
        &self,
        session: GameSessionId,
    ) -> Result<(), AdmissionRefusal> {
        let bound = self
            .states
            .progression_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?
            .contains_key(&session);
        let mut quests = self
            .states
            .quest_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        if let Some(entry) = quests.get_mut(&session)
            && entry.retry_at.is_none()
            && entry.copy.as_ref().is_none_or(|copy| {
                copy.pending_obligations().next().is_some()
                    || (bound && !copy.xp_obligations().is_empty())
            })
        {
            entry.retry_at = Some(std::time::Instant::now() + QUEST_OBLIGATION_RETRY);
        }
        Ok(())
    }
}
