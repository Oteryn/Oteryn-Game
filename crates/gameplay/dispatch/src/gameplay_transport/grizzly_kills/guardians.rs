//! Bounded native world guardian groups, one stable slot per authored position.
use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::guardians::{note_projected_death};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn refresh_quest_guardians(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().refresh_quest_guardians(session).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn quest_guardian_for_test(
        &self,
        key: &str,
    ) -> Option<ExactActorRef> {
        self.quests().quest_guardian_for_test(key).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn quest_guardians_for_test(
        &self,
        key: &str,
    ) -> Vec<ExactActorRef> {
        self.quests().quest_guardians_for_test(key).await
    }
}
