use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub fn progression_binding(
        &self,
        session: GameSessionId,
    ) -> Option<std::sync::Arc<SessionProgressionBinding>> {
        self.owners.progression_binding(session)
    }
}
