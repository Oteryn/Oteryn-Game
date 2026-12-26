//! Core part of `gameplay_transport::soul_war_callbacks::greed::retention_test`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::Digest;
use super::*;

#[derive(Debug)]
pub struct Snapshot {
    pub original_due: u64,
    pub sampled_at: u64,
    pub occurrence: Option<ThinkOccurrence>,
    pub remaining: Vec<GreedEffect>,
    pub committed: usize,
}

impl SoulWarCallbacks {
    pub fn pause_greed_before_think_for_test(
        &mut self,
        actor: ExactActorRef,
    ) -> Result<Arc<tokio::sync::Notify>, ()> {
        if self.greed_work.pause_before_think.is_some() {
            return Err(());
        }
        let notify = Arc::new(tokio::sync::Notify::new());
        self.greed_work.pause_before_think = Some((actor, Arc::clone(&notify)));
        Ok(notify)
    }

    pub fn pause_greed_after_health_for_test(&mut self) -> Result<Arc<tokio::sync::Notify>, ()> {
        if self.greed_work.pause_after_health.is_some() {
            return Err(());
        }
        let notify = Arc::new(tokio::sync::Notify::new());
        self.greed_work.pause_after_health = Some(Arc::clone(&notify));
        Ok(notify)
    }

    pub fn pause_greed_after_spawn_for_test(
        &mut self,
        creature: &'static str,
    ) -> Result<Arc<tokio::sync::Notify>, ()> {
        if self.greed_work.pause_after_spawn.is_some() {
            return Err(());
        }
        let notify = Arc::new(tokio::sync::Notify::new());
        self.greed_work.pause_after_spawn = Some((creature, Arc::clone(&notify)));
        Ok(notify)
    }

    pub fn greed_pending_for_test(&self) -> Option<Snapshot> {
        let pending = self.greed_work.pending.as_ref()?;
        Some(Snapshot {
            original_due: pending.original_due,
            sampled_at: pending.sampled_at,
            occurrence: match pending.origin {
                Origin::Think { occurrence, .. } => Some(occurrence),
                Origin::Timer => None,
            },
            remaining: pending.effects.iter().copied().collect(),
            committed: pending.committed,
        })
    }

    pub fn greed_observed_for_test(
        &self,
        actor: ExactActorRef,
    ) -> Option<(u64, bool, Option<ThinkOccurrence>)> {
        self.observed
            .iter()
            .find(|entry| entry.actor == actor)
            .map(|entry| (entry.id, entry.death_observed, entry.last_think))
    }

    pub fn greed_timer_due_for_test(&self) -> Option<u64> {
        self.greed
            .next_due_ms()
            .and_then(|due| due.checked_mul(1_000))
    }

    pub fn greed_spawn_due_for_test(&self, key: &str) -> Option<u64> {
        // Inspect copies of actual queued DATA. This never mutates, installs or
        // executes a timer in the physical owner, including recovered entry delays.
        let mut clock = self.greed.clone();
        while let Some((due, effect)) = clock.take_next_due_through(u64::MAX) {
            if matches!(effect, GreedEffect::SpawnMonster { creature_key, .. } if creature_key == key)
            {
                return due.checked_mul(1_000);
            }
        }
        None
    }
}
