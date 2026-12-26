use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The progression binding of `session`; `None` for an unbound or unknown session. The lock
    /// is released before the caller awaits.
    pub fn progression_binding(
        &self,
        session: GameSessionId,
    ) -> Option<std::sync::Arc<SessionProgressionBinding>> {
        session_progression_binding(&self.states.progression_sessions, session)
    }
}
