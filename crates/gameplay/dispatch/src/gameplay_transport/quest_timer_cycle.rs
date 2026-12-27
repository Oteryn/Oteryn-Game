//! Bounded original-actor quest consequences in the existing Channel clock owner.
use super::ComposedFreshAdmission;
use crate::foundation::{ExactActorRef, GameSessionId};
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_quest_timers(&self, actor: ExactActorRef, session: GameSessionId) {
        self.quests().drain_quest_timers(actor, session).await;
    }
}
