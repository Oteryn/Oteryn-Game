//! Bounded physical-source batching, independent of reward/credited-player admission.
//! The native lethal owner freezes the canonical occurrence and catalogue class;
//! persistence is polled after runtime locks are released (PUBPROJ owner2026-11-07).
use super::ComposedFreshAdmission;
use crate::durability::public_projections::daily_kills::{KILL_BATCH_MAX, KILL_PENDING_MAX};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::public_kill_statistics::CaptureQueue;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::public_kill_statistics::ActivityKillSourceOwner;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// One finite source pass, also used by the autonomous owner so idle Worlds
    /// can supply proven zero-day coverage. Errors retain the original batch.
    pub(super) async fn flush_daily_kill_statistics(&self) -> bool {
        self.flush_daily_kill_statistics_pass(None).await
    }
    /// Call only after serving joined every physical producer and quiesced the
    /// shared input gate. Failure retains its pending facts and dirty source cut.
    pub(super) async fn finish_daily_kill_statistics(
        &self,
        proof: &super::serving::QuiescedKillOwners,
    ) {
        for _ in 0..=KILL_PENDING_MAX / KILL_BATCH_MAX {
            if self.flush_daily_kill_statistics_pass(Some(proof)).await {
                break;
            }
            tokio::task::yield_now().await;
        }
    }
    /// The lifecycle holds the Instance transition lock while checking both
    /// retirement witnesses. Its local owner group has joined before this call;
    /// no shared Channel input gate is closed and no authority is installed.
    pub(super) async fn finish_activity_daily_kills(&self) -> bool {
        if !self.states.kill_source_owner.joined()
            || !self
                .runtime
                .lock()
                .await
                .activity_retirement_empty()
                .unwrap_or(false)
        {
            return false;
        }
        let proof = super::serving::QuiescedKillOwners::after_owners_joined();
        for _ in 0..=KILL_PENDING_MAX / KILL_BATCH_MAX {
            if self.flush_daily_kill_statistics_pass(Some(&proof)).await {
                return true;
            }
            tokio::task::yield_now().await;
        }
        false
    }
    async fn flush_daily_kill_statistics_pass(
        &self,
        quiesced: Option<&super::serving::QuiescedKillOwners>,
    ) -> bool {
        let (binding, queue, batch) = {
            let runtime = self.runtime.lock().await;
            let queue = self.states.attack.lock().await.kills().clone();
            let now_ms = super::npc_trade_command::unix_ms_now();
            if queue.statistics().state().finalized {
                return true;
            }
            queue.statistics().prune_retained(&runtime);
            let batch = if let Some(proof) = quiesced {
                queue.statistics().final_batch(now_ms, proof)
            } else {
                queue.statistics().batch(now_ms, false)
            };
            let Some(batch) = batch else {
                return false;
            };
            (runtime.binding(), queue, batch)
        };
        // A final source cut is possible only after every pending item fits the
        // acknowledged batch; callers quiesce input/owners before requesting it.
        let final_cut = quiesced.is_some() && !batch.more;
        if self
            .root
            .flush_public_daily_kills(
                self.character,
                self.holder,
                binding.runtime_scope(),
                binding.scope_generation(),
                batch.events.clone(),
                batch.cut_ms,
                batch.gap_ms,
                final_cut,
            )
            .await
            .is_ok()
        {
            queue.statistics().acknowledge(&batch);
            if final_cut {
                queue.statistics().state().finalized = true;
            }
            !batch.more
        } else {
            false
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod instance_source_tests {
    use super::ActivityKillSourceOwner;
    use std::future::Future;
    #[tokio::test]
    async fn instance_final_cut_waits_for_join_and_cannot_restart_owner() {
        let owner = ActivityKillSourceOwner::default();
        assert!(owner.start());
        let mut stopping = std::pin::pin!(owner.stop_and_join());
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(
                stopping.as_mut().poll(cx).is_pending()
            ))
            .await
        );
        assert!(owner.stop_requested());
        assert!(!owner.joined());
        owner.complete();
        stopping.await;
        assert!(owner.joined());
        assert!(!owner.start());
    }
    #[tokio::test]
    async fn empty_instance_stop_prevents_late_owner_discovery() {
        let owner = ActivityKillSourceOwner::default();
        owner.stop_and_join().await;
        assert!(owner.joined());
        assert!(!owner.start());
    }
}
