use super::*;
use crate::durability::prey::PreyCheckpointBatch;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::AdmissionRetryBudget;
use crate::gameplay_transport::host::AdmittedSession;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_progression::prey::difficulty::{PreyActivityKind, PreyDefenseMode};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::prey::live::SlotActivity;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::prey::live::{LivePrey, PreyActivity};

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn flush_prey(&self, session: GameSessionId) -> bool {
        let budget = AdmissionRetryBudget::for_command(self.root);
        self.flush_prey_with_budget(session, &budget).await
    }

    pub async fn flush_prey_with_budget(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> bool {
        if !self
            .host
            .spell_states()
            .lock()
            .await
            .prey
            .iter()
            .any(|p| p.session == session && (!p.pending.is_empty() || p.has_spending()))
        {
            return true;
        }
        if self.host.drain_kill_rewards(session).await
            != crate::gameplay_transport::host::DrainOutcome::Drained
        {
            return false;
        }
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return false;
        };
        self.flush_prey_under_lane_with_budget(session, &permit, budget)
            .await
    }

    pub(super) async fn prey_request_checkpoint(
        &self,
        session: GameSessionId,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Option<Vec<PreyCheckpointBatch>> {
        let budget = AdmissionRetryBudget::for_command(self.root);
        if !self.prey_checkpoint_ready(session, permit, &budget).await {
            return None;
        }
        self.host
            .spell_states()
            .lock()
            .await
            .prey
            .iter()
            .find(|prey| prey.session == session)
            .map_or_else(|| Some(Vec::new()), LivePrey::request_checkpoints)
    }

    pub(super) async fn retain_prey_checkpoint(
        &self,
        session: GameSessionId,
        checkpoints: Vec<PreyCheckpointBatch>,
    ) {
        if let Some(prey) = self
            .host
            .spell_states()
            .lock()
            .await
            .prey
            .iter_mut()
            .find(|prey| prey.session == session)
        {
            prey.pending = checkpoints;
        }
    }

    pub(super) async fn settle_prey_checkpoint(
        &self,
        session: GameSessionId,
        checkpoints: &[PreyCheckpointBatch],
        reply: wire::Reply,
        permanent: [bool; 3],
    ) -> bool {
        let mut states = self.host.spell_states().lock().await;
        let Some(prey) = states.prey.iter_mut().find(|prey| prey.session == session) else {
            return false;
        };
        prey.apply_checkpoint(checkpoints, reply, permanent);
        true
    }

    pub async fn flush_prey_under_lane_with_budget(
        &self,
        session: GameSessionId,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        budget: &AdmissionRetryBudget<'_>,
    ) -> bool {
        if !self.prey_checkpoint_ready(session, permit, budget).await {
            return false;
        }
        // First reconcile a retained attempt, then persist any hunting accumulated meanwhile.
        for _ in 0..2 {
            if !self.flush_prey_once(session, budget).await {
                return false;
            }
            if !self
                .host
                .spell_states()
                .lock()
                .await
                .prey
                .iter()
                .any(|p| p.session == session && (!p.pending.is_empty() || p.has_spending()))
            {
                return true;
            }
        }
        false
    }
    async fn prey_checkpoint_ready(
        &self,
        session: GameSessionId,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        budget: &AdmissionRetryBudget<'_>,
    ) -> bool {
        if permit
            .check_channel(self.world_id, self.channel_id)
            .is_err()
        {
            return false;
        }
        let Ok(Some(fence)) = budget
            .retry_durability("prey_checkpoint_fence", || {
                self.current_quest_fence_durable(session)
            })
            .await
        else {
            return false;
        };
        // A bonus mutation must not reprice an already captured party reward. The lane
        // prevents new deaths until the mutation and its live projection are installed.
        !self
            .host
            .attack()
            .lock()
            .await
            .kills()
            .blocks_prey(fence.character_id.as_bytes())
    }

    async fn flush_prey_once(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> bool {
        let pending = {
            let mut states = self.host.spell_states().lock().await;
            let Some(p) = states.prey.iter_mut().find(|p| p.session == session) else {
                return true;
            };
            if p.pending.is_empty() {
                let Some(checkpoints) = p.request_checkpoints() else {
                    return false;
                };
                p.pending = checkpoints;
            }
            p.pending.first().cloned()
        };
        let Some((occurrence, checkpoints)) = pending else {
            return true;
        };
        let store =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone());
        let Ok(current) = budget
            .retry_durability("prey_checkpoint_session", || {
                store.try_current_session(session)
            })
            .await
        else {
            return false;
        };
        let Some(item) = crate::gameplay_transport::host::item_fence_of(current) else {
            return false;
        };
        let admitted = AdmittedSession {
            game_session_id: session,
            world_id: item.runtime_scope.world_id(),
            channel_id: self.channel_id,
            runtime_actor: None,
            first_entry: crate::gameplay_transport::host::FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: crate::gameplay_transport::host::SessionContinuity::FRESH,
            item_fence: Some(item),
        };
        let Ok((reply, permanent)) = self
            .prey_commit(
                admitted,
                occurrence,
                PreyMutation::Checkpoint(checkpoints.clone()),
            )
            .await
        else {
            return false;
        };
        // A refusal must retain the exact pending binding for reconciliation.
        if reply.status != 0 {
            return false;
        }
        self.settle_prey_checkpoint(session, &[(occurrence, checkpoints)], reply, permanent)
            .await;
        true
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
