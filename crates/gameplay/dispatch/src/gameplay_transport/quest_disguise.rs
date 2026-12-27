//! Cosmetic projection consumes only a fenced Quest copy and this generation's Creature policy.
use super::{ComposedFreshAdmission, GameSessionId};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_disguise::qualified_carried_disguise;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn refresh_quest_disguise(&self, session: GameSessionId) -> bool {
        self.quests().refresh_quest_disguise(session).await
    }
}
