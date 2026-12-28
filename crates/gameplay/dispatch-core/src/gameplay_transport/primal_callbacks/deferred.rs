//! Core part of `gameplay_transport::primal_callbacks::deferred`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::PrimalMenaceEffect;
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::WaveKind;

/// Deferred callbacks belong to the source room, not the parent's live actor.
/// In particular Pod and presentation closures survive the parent disappearing.
#[derive(Debug, Default, Clone)]
pub struct DeferredCallbacks(pub Vec<DeferredOccurrence>, u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredOccurrence {
    pub id: u64,
    pub effect: PrimalMenaceEffect,
    pub replacement_removed: bool,
    pub original_due_ms: u64,
}

impl DeferredCallbacks {
    #[cfg(any(test, feature = "test-support"))]
    pub fn enqueue(&mut self, effect: PrimalMenaceEffect) -> Result<(), ()> {
        self.enqueue_at(effect, 0)
    }
    pub fn enqueue_at(
        &mut self,
        effect: PrimalMenaceEffect,
        executed_at_ms: u64,
    ) -> Result<(), ()> {
        if self.0.len() >= 128 {
            return Err(());
        }
        let id = self.1.checked_add(1).ok_or(())?;
        self.0.push(DeferredOccurrence {
            id,
            effect,
            replacement_removed: false,
            original_due_ms: match effect {
                PrimalMenaceEffect::SpawnSparkle { at_ms, .. }
                | PrimalMenaceEffect::ScheduledSpawn { at_ms, .. } => at_ms,
                PrimalMenaceEffect::ReplaceWithFungosaurus { .. } => executed_at_ms,
            },
        });
        self.1 = id;
        Ok(())
    }
    pub fn peek_due_through(
        &self,
        now_ms: u64,
        eligible_through_ms: u64,
    ) -> Result<Option<DeferredOccurrence>, ()> {
        Ok(self
            .0
            .iter()
            .filter(|queued| queued.original_due_ms <= now_ms.min(eligible_through_ms))
            .min_by_key(|queued| (queued.original_due_ms, queued.id))
            .copied())
    }
    pub fn original_next_due(&self) -> Option<u64> {
        self.0.iter().map(|queued| queued.original_due_ms).min()
    }
    /// Read-only observation of source work that the real native Think enqueued.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn original_deadlines_for_test(&self) -> Vec<(u64, u64)> {
        self.0
            .iter()
            .map(|work| (work.id, work.original_due_ms))
            .collect()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn retry(&mut self, occurrence: DeferredOccurrence) -> Result<(), ()> {
        if self.0.len() >= 128 || occurrence.id == 0 || occurrence.id > self.1 {
            return Err(());
        }
        let index = self.0.partition_point(|queued| queued.id < occurrence.id);
        if self
            .0
            .get(index)
            .is_some_and(|queued| queued.id == occurrence.id)
        {
            return Err(());
        }
        self.0.insert(index, occurrence);
        Ok(())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_due(&mut self, now_ms: u64, parent_live: bool) -> Vec<DeferredOccurrence> {
        let mut due = Vec::new();
        self.0.retain(|occurrence| {
            let at = match &occurrence.effect {
                PrimalMenaceEffect::SpawnSparkle { at_ms, .. }
                | PrimalMenaceEffect::ScheduledSpawn { at_ms, .. } => *at_ms,
                PrimalMenaceEffect::ReplaceWithFungosaurus { .. } => 0,
            };
            if at > now_ms {
                return true;
            }
            if parent_live
                || !matches!(
                    occurrence.effect,
                    PrimalMenaceEffect::ScheduledSpawn {
                        kind: WaveKind::Beast,
                        ..
                    }
                )
            {
                due.push(*occurrence);
            }
            false
        });
        due
    }
    /// Inspect the original occurrence without moving it across a Map await.
    #[cfg(any(test, feature = "test-support"))]
    pub fn peek_due(&mut self, now_ms: u64, parent_live: bool) -> Option<DeferredOccurrence> {
        self.peek_due_registered_through(now_ms, now_ms, parent_live)
    }
    pub fn peek_due_registered_through(
        &mut self,
        now_ms: u64,
        cutoff_ms: u64,
        parent_registered: bool,
    ) -> Option<DeferredOccurrence> {
        self.0.retain(|occurrence| {
            parent_registered
                || occurrence.original_due_ms > now_ms.min(cutoff_ms)
                || !matches!(
                    occurrence.effect,
                    PrimalMenaceEffect::ScheduledSpawn {
                        kind: WaveKind::Beast,
                        ..
                    }
                )
        });
        self.peek_due_through(now_ms, cutoff_ms).ok().flatten()
    }
    /// Remove only after its physical source effect committed synchronously.
    pub fn acknowledge(&mut self, id: u64) -> Result<(), ()> {
        let index = self
            .0
            .iter()
            .position(|occurrence| occurrence.id == id)
            .ok_or(())?;
        self.0.remove(index);
        Ok(())
    }
    pub fn next_due(&self) -> Option<u64> {
        self.0
            .iter()
            .map(|occurrence| match &occurrence.effect {
                PrimalMenaceEffect::SpawnSparkle { .. }
                | PrimalMenaceEffect::ScheduledSpawn { .. } => occurrence.original_due_ms,
                PrimalMenaceEffect::ReplaceWithFungosaurus { .. } => 0,
            })
            .min()
    }
}
