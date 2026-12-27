//! Freeze personal objective eligibility on the lethal turn; drain on the existing kill queue.
use super::{
    ComposedFreshAdmission,
    kill_reward::{KillSettlementQueue, PendingKillSettlement},
};
use crate::foundation::{ChannelRuntimeV1, GameSessionId};

pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kill_objectives::apply_in_transaction;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kill_objectives::{
    boss_objective_recipients, capture, has_grave_boss_credit, publish,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn refresh_native_objective_snapshot(&self, session: GameSessionId) {
        self.quests()
            .refresh_native_objective_snapshot(session)
            .await;
    }

    pub(super) fn refresh_native_objective_snapshot_in_runtime(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        queue: &KillSettlementQueue,
    ) {
        self.quests()
            .refresh_native_objective_snapshot_in_runtime(runtime, session, queue);
    }

    pub(super) async fn refresh_native_objective_recipients(&self, entry: &PendingKillSettlement) {
        self.quests()
            .refresh_native_objective_recipients(entry)
            .await;
    }
}
