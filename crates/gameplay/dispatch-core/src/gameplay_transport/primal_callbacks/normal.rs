//! Core part of `gameplay_transport::primal_callbacks::normal`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;
use crate::ai_think::profile_schedule::ProfileAbilityProposal;
use crate::ai_think::summon_plan::ReservedNativeThinkBatch;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

#[derive(Debug, Default)]
pub struct RetainedNativeResults {
    proposals: Vec<ProfileAbilityProposal>,
    actors: Vec<ExactActorRef>,
    overflow: bool,
}

/// Original opaque reservation, never recreated from actor IDs or a later clock.
pub struct PendingNormalPrimal {
    pub batch: Arc<ReservedNativeThinkBatch>,
    pub source_known: AtomicBool,
    pub ai_known: AtomicBool,
    pub due_known: AtomicBool,
    results: Mutex<RetainedNativeResults>,
}

impl std::fmt::Debug for PendingNormalPrimal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingNormalPrimal")
            .field("source_known", &self.source_known.load(Ordering::Acquire))
            .field("ai_known", &self.ai_known.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl PendingNormalPrimal {
    pub fn prepare(batch: impl Into<Arc<ReservedNativeThinkBatch>>) -> Result<Arc<Self>, ()> {
        let batch = batch.into();
        let count = batch.occurrences().len();
        let bound = count
            .checked_mul(
                crate::ai_think::profile_schedule::MAX_ATTACK_ENTRIES
                    + crate::ai_think::profile_schedule::MAX_DEFENCE_ENTRIES,
            )
            .ok_or(())?;
        let mut results = RetainedNativeResults::default();
        results.proposals.try_reserve_exact(bound).map_err(|_| ())?;
        results.actors.try_reserve_exact(count).map_err(|_| ())?;
        Ok(Arc::new(Self {
            batch,
            source_known: AtomicBool::new(false),
            ai_known: AtomicBool::new(false),
            due_known: AtomicBool::new(false),
            results: Mutex::new(results),
        }))
    }
    pub fn batch(&self) -> &ReservedNativeThinkBatch {
        &self.batch
    }
    pub fn shared_batch(&self) -> Arc<ReservedNativeThinkBatch> {
        Arc::clone(&self.batch)
    }
    pub fn source_known(&self) -> bool {
        self.source_known.load(Ordering::Acquire)
    }
    pub fn source_ready(&self) -> bool {
        self.source_known() && self.due_known.load(Ordering::Acquire)
    }
    pub fn ai_known(&self) -> bool {
        self.ai_known.load(Ordering::Acquire)
    }
    pub fn finish_ai(&self) {
        self.ai_known.store(true, Ordering::Release);
    }
    pub fn record_report(
        &self,
        actor: ExactActorRef,
        proposals: impl Iterator<Item = ProfileAbilityProposal>,
    ) {
        let mut results = self
            .results
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if results.actors.contains(&actor) {
            return;
        }
        for proposal in proposals {
            if results.proposals.len() == results.proposals.capacity() {
                results.overflow = true;
                return;
            }
            results.proposals.push(proposal);
        }
        if results.actors.len() == results.actors.capacity() {
            results.overflow = true;
            return;
        }
        results.actors.push(actor);
    }
    pub fn results(&self) -> Result<(Vec<ProfileAbilityProposal>, Vec<ExactActorRef>), ()> {
        let results = self
            .results
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.ai_known() || results.overflow {
            return Err(());
        }
        let mut proposals = Vec::new();
        proposals
            .try_reserve_exact(results.proposals.len())
            .map_err(|_| ())?;
        proposals.extend(results.proposals.iter().cloned());
        let mut actors = Vec::new();
        actors
            .try_reserve_exact(results.actors.len())
            .map_err(|_| ())?;
        actors.extend_from_slice(&results.actors);
        Ok((proposals, actors))
    }
}

impl PrimalCallbacks {
    pub fn normal_pending(&self) -> Option<Arc<PendingNormalPrimal>> {
        self.normal.as_ref().map(Arc::clone)
    }
    pub(in crate::gameplay_transport) fn prepare_normal(
        &mut self,
        batch: impl Into<Arc<ReservedNativeThinkBatch>>,
    ) -> Result<(), ()> {
        if self.normal.is_some() {
            return Err(());
        }
        self.normal = Some(PendingNormalPrimal::prepare(batch)?);
        Ok(())
    }
    pub fn prepare_normal_shared(
        &mut self,
        batch: Arc<ReservedNativeThinkBatch>,
    ) -> Result<(), ()> {
        self.prepare_normal(batch)
    }
    pub fn complete_normal(&mut self, expected: &Arc<PendingNormalPrimal>) -> Result<(), ()> {
        if !expected.ai_known()
            || !self
                .normal
                .as_ref()
                .is_some_and(|pending| Arc::ptr_eq(pending, expected))
        {
            return Err(());
        }
        self.normal = None;
        Ok(())
    }
}
