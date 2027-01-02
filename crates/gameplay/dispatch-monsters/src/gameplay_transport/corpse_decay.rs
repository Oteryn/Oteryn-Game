//! D113/D135 and NIGHT-W1 decision 11: corpse deadlines are independent of ordinary Ground.

use crate::durability::item_decay_retire::{CorpseDecayFence, DECAYED_CORPSES_PER_BATCH};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use std::time::Duration;

/// How long one round of the clock goes on while corpses are due. A round is due every second.
pub const ROUND_TIME: Duration = Duration::from_secs(1);

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// Called by the server's one-second item clock, including with no connected players: retire
    /// every corpse that is due, so that a fast hunt leaves no backlog behind. The lane is free
    /// between two transactions, and each of these has its own turn for the database.
    pub async fn drain_due_corpses(&self) {
        self.age_corpses_in_memory().await;
        let started = tokio::time::Instant::now();
        while self
            .root
            .with_own_background_operation(
                self.drain_corpse_deadline_unit(1, DECAYED_CORPSES_PER_BATCH),
            )
            .await
            && started.elapsed() < ROUND_TIME
        {}
    }

    /// One corpse, for the tests that follow a single retirement.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn drain_corpse_deadlines(&self) {
        self.drain_corpse_deadline_batch(1).await;
    }

    /// `budget` corpses one after the other, for the tests that follow single retirements.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn drain_corpse_deadline_batch(&self, budget: usize) {
        self.root
            .with_background_operation(self.drain_corpse_deadline_unit(budget, 1))
            .await;
    }

    /// Up to `passes` transactions of up to `corpses` corpses under one lane permit. Each pass
    /// reads a fresh schedule, so it also recovers partial drains after a restart, and each
    /// retirement proves the deadline and the durable fences again. Answers whether the last pass
    /// left corpses that are due.
    pub async fn drain_corpse_deadline_unit(&self, passes: usize, corpses: usize) -> bool {
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return false;
        };
        let mut batch_fence = None;
        let mut more = false;
        for _ in 0..passes {
            let fence = {
                let runtime = self.runtime.lock().await;
                if runtime.binding().world_id() != self.world_id {
                    return false;
                }
                let Ok(owner) = runtime.owner_fence() else {
                    return false;
                };
                CorpseDecayFence {
                    runtime_scope: runtime.binding().runtime_scope(),
                    scope_ownership_generation: owner.generation(),
                }
            };
            if batch_fence.is_some_and(|previous| previous != fence) {
                break;
            }
            batch_fence = Some(fence);
            let Some(left) = self
                .drain_corpse_deadline_pass(&permit, fence, corpses)
                .await
            else {
                return false;
            };
            more = left;
        }
        more
    }
}
