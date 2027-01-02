//! Core part of `gameplay_transport::monster_profile_cycle::retained`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::turn_catalogue::TurnCatalogue;
use super::*;
use crate::ai_think::profile_schedule::ProfileAbilityProposal;
use crate::ai_think::summon_plan::ReservedNativeThinkBatch;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::soul_war_callbacks::RetainedSoulWarAttack;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct RetainedProposal {
    pub proposal: ProfileAbilityProposal,
    pub soul_war: Option<Arc<RetainedSoulWarAttack>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consumer {
    SoulWar,
    Native,
    Physical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    Prelude(Consumer),
    Proposal(usize, Consumer),
    Drain,
    Items,
}

impl Default for Cursor {
    fn default() -> Self {
        Self::Prelude(Consumer::SoulWar)
    }
}

impl Cursor {
    fn successor(self, count: usize) -> Result<Self, ()> {
        use Consumer::{Native, Physical, SoulWar};
        match self {
            Self::Prelude(SoulWar) => Ok(Self::Prelude(Native)),
            Self::Prelude(Native) => Ok(Self::Prelude(Physical)),
            Self::Prelude(Physical) if count == 0 => Ok(Self::Drain),
            Self::Prelude(Physical) => Ok(Self::Proposal(0, SoulWar)),
            Self::Proposal(index, SoulWar) if index < count => Ok(Self::Proposal(index, Native)),
            Self::Proposal(index, Native) if index < count => Ok(Self::Proposal(index, Physical)),
            Self::Proposal(index, Physical) if index.checked_add(1) == Some(count) => {
                Ok(Self::Drain)
            }
            Self::Proposal(index, Physical) if index < count => {
                Ok(Self::Proposal(index + 1, SoulWar))
            }
            Self::Drain => Ok(Self::Items),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Default)]
pub struct Progress {
    source_known: bool,
    source_due: Option<u64>,
    ai_known: bool,
    movement: Option<Option<u64>>,
    heals_known: bool,
    fields_known: bool,
    proposals: Vec<RetainedProposal>,
    actors: Vec<ExactActorRef>,
    rejected: bool,
    pub cursor: Cursor,
}

/// The opaque reservation and source DATA are retained before any consumer await.
/// A later actor/type observation can neither mint nor replace a captured proposal.
pub struct PendingProfilePass {
    pub batch: Arc<ReservedNativeThinkBatch>,
    actor_bound: usize,
    proposal_bound: usize,
    progress: Mutex<Progress>,
}

impl std::fmt::Debug for PendingProfilePass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingProfilePass")
            .field("observed_at_us", &self.batch.observed_at_us())
            .field("progress", &self.progress)
            .finish_non_exhaustive()
    }
}

impl PendingProfilePass {
    pub fn prepare(batch: Arc<ReservedNativeThinkBatch>) -> Result<Arc<Self>, ()> {
        let actor_bound = batch.occurrences().len();
        let proposal_bound = actor_bound
            .checked_mul(
                crate::ai_think::profile_schedule::MAX_ATTACK_ENTRIES
                    + crate::ai_think::profile_schedule::MAX_DEFENCE_ENTRIES,
            )
            .ok_or(())?;
        let mut progress = Progress::default();
        progress
            .proposals
            .try_reserve_exact(proposal_bound)
            .map_err(|_| ())?;
        progress
            .actors
            .try_reserve_exact(actor_bound)
            .map_err(|_| ())?;
        Ok(Arc::new(Self {
            batch,
            actor_bound,
            proposal_bound,
            progress: Mutex::new(progress),
        }))
    }
    fn progress(&self) -> std::sync::MutexGuard<'_, Progress> {
        self.progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn batch(&self) -> &ReservedNativeThinkBatch {
        &self.batch
    }
    pub fn shared_batch(&self) -> Arc<ReservedNativeThinkBatch> {
        Arc::clone(&self.batch)
    }
    pub fn source_known(&self) -> bool {
        self.progress().source_known
    }
    pub fn finish_source(&self, primal_due: Option<u64>, rotten_due: Option<u64>) {
        let mut progress = self.progress();
        progress.source_due = primal_due.into_iter().chain(rotten_due).min();
        progress.source_known = true;
    }
    pub fn source_due(&self) -> Option<u64> {
        self.progress().source_due
    }
    pub fn ai_known(&self) -> bool {
        self.progress().ai_known
    }
    /// Called synchronously beside the AI owner's sequence/deadline commit.
    pub fn record_report(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        actor: ExactActorRef,
        proposals: impl IntoIterator<Item = ProfileAbilityProposal>,
    ) {
        let mut progress = self.progress();
        if progress.rejected || progress.actors.contains(&actor) {
            return;
        }
        if progress.ai_known
            || progress.actors.len() == self.actor_bound
            || !self
                .batch
                .occurrences()
                .iter()
                .any(|occurrence| occurrence.actor == actor)
        {
            progress.rejected = true;
            return;
        }
        for proposal in proposals {
            if proposal.issuer != actor || progress.proposals.len() == self.proposal_bound {
                progress.rejected = true;
                return;
            }
            let soul_war = match super::super::soul_war_callbacks::capture_attack_proposal(
                runtime,
                room,
                native,
                &proposal,
                self.batch.observed_at_us(),
            ) {
                Ok(source) => source.map(Arc::new),
                Err(()) => {
                    progress.rejected = true;
                    return;
                }
            };
            progress
                .proposals
                .push(RetainedProposal { proposal, soul_war });
        }
        progress.actors.push(actor);
    }
    pub fn finish_ai(&self) -> Result<(), ()> {
        let mut progress = self.progress();
        if progress.rejected || !progress.source_known {
            return Err(());
        }
        progress.ai_known = true;
        Ok(())
    }
    pub fn results(&self) -> Result<(Vec<ProfileAbilityProposal>, Vec<ExactActorRef>), ()> {
        let progress = self.progress();
        if !progress.ai_known || progress.rejected {
            return Err(());
        }
        let mut proposals = Vec::new();
        proposals
            .try_reserve_exact(progress.proposals.len())
            .map_err(|_| ())?;
        proposals.extend(
            progress
                .proposals
                .iter()
                .map(|retained| retained.proposal.clone()),
        );
        let mut actors = Vec::new();
        actors
            .try_reserve_exact(progress.actors.len())
            .map_err(|_| ())?;
        actors.extend_from_slice(&progress.actors);
        Ok((proposals, actors))
    }
    pub fn movement(&self) -> Option<Option<u64>> {
        self.progress().movement
    }
    pub fn finish_movement(&self, due: Option<u64>) {
        self.progress().movement = Some(due);
    }
    pub fn heals_known(&self) -> bool {
        self.progress().heals_known
    }
    pub fn finish_heals(&self) {
        self.progress().heals_known = true;
    }
    pub fn fields_known(&self) -> bool {
        self.progress().fields_known
    }
    pub fn finish_fields(&self) {
        self.progress().fields_known = true;
    }
    pub fn consumers_ready(&self) -> Result<bool, ()> {
        let progress = self.progress();
        if progress.rejected {
            return Err(());
        }
        Ok(progress.ai_known && progress.fields_known)
    }
    pub fn current(&self) -> Result<(Cursor, Option<RetainedProposal>), ()> {
        let progress = self.progress();
        if !progress.ai_known || progress.rejected || !progress.fields_known {
            return Err(());
        }
        let proposal = match progress.cursor {
            Cursor::Proposal(index, _) => Some(progress.proposals.get(index).ok_or(())?.clone()),
            _ => None,
        };
        Ok((progress.cursor, proposal))
    }
    pub fn advance(&self, expected: Cursor) -> Result<(), ()> {
        let mut progress = self.progress();
        if progress.rejected || progress.cursor != expected {
            return Err(());
        }
        progress.cursor = expected.successor(progress.proposals.len())?;
        Ok(())
    }
    pub fn items_ready(&self) -> bool {
        let progress = self.progress();
        !progress.rejected && progress.cursor == Cursor::Items
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct ProfilePassSnapshot {
    pub observed_at_us: u64,
    pub completed_physical: usize,
    pub proposals: Vec<(ProfileAbilityProposal, bool)>,
}

#[derive(Debug, Default)]
pub struct ProfilePassOwner {
    pub pending: Option<Arc<PendingProfilePass>>,
    pub(super) memory: super::memory_turn::MemoryTurnState,
    catalogue: Option<Arc<TurnCatalogue>>,
    pub plans: crate::gameplay_transport::monster_plan::MonsterPlans,
    #[cfg(any(test, feature = "test-support"))]
    pause_after_physical: Option<(usize, Arc<tokio::sync::Notify>)>,
    #[cfg(any(test, feature = "test-support"))]
    pause_before_native: Option<(Option<&'static str>, Arc<tokio::sync::Notify>)>,
    #[cfg(any(test, feature = "test-support"))]
    pub ghulosh_profile_return_pause: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
    #[cfg(any(test, feature = "test-support"))]
    pub ghulosh_map_read_pause: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
}

impl ProfilePassOwner {
    pub fn catalogue(&mut self, native: &NativeGameplayState) -> Arc<TurnCatalogue> {
        if let Some(held) = self.catalogue.as_ref().filter(|held| held.is_of(native)) {
            return Arc::clone(held);
        }
        let read = Arc::new(TurnCatalogue::read(native));
        self.catalogue = Some(Arc::clone(&read));
        read
    }
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }
    /// Original due for the global arbiter, never a retry clock or sentinel.
    pub fn next_due(&self, runtime: &ChannelRuntimeV1) -> Result<Option<u64>, ()> {
        self.pending
            .as_ref()
            .map(|pending| {
                pending
                    .batch
                    .current_for(runtime)
                    .then_some(pending.batch.observed_at_us())
                    .ok_or(())
            })
            .transpose()
    }
    pub fn pending(&self) -> Option<Arc<PendingProfilePass>> {
        self.pending.as_ref().map(Arc::clone)
    }
    pub fn prepare(
        &mut self,
        batch: Arc<ReservedNativeThinkBatch>,
    ) -> Result<Arc<PendingProfilePass>, ()> {
        if self.pending.is_some() {
            return Err(());
        }
        let pending = PendingProfilePass::prepare(batch)?;
        self.pending = Some(Arc::clone(&pending));
        Ok(pending)
    }
    pub fn complete(&mut self, expected: &Arc<PendingProfilePass>) -> Result<(), ()> {
        if !expected.items_ready()
            || !self
                .pending
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, expected))
        {
            return Err(());
        }
        self.pending = None;
        Ok(())
    }
    /// Read the actual retained order/cursor; no proposal or source proof is created.
    #[cfg(any(test, feature = "test-support"))]
    pub fn snapshot_for_test(&self) -> Option<ProfilePassSnapshot> {
        let pending = self.pending.as_ref()?;
        let progress = pending.progress();
        let completed_physical = match progress.cursor {
            Cursor::Prelude(_) => 0,
            Cursor::Proposal(index, _) => index,
            Cursor::Drain | Cursor::Items => progress.proposals.len(),
        };
        Some(ProfilePassSnapshot {
            observed_at_us: pending.batch.observed_at_us(),
            completed_physical,
            proposals: progress
                .proposals
                .iter()
                .map(|retained| (retained.proposal.clone(), retained.soul_war.is_some()))
                .collect(),
        })
    }

    /// Pause at the native prelude, or at the native consumer of a selected ability.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(
        dead_code,
        reason = "the PostgreSQL refusal case is mounted in one shard"
    )]
    pub fn pause_before_native_for_test(
        &mut self,
        ability: Option<&'static str>,
    ) -> Arc<tokio::sync::Notify> {
        let ready = Arc::new(tokio::sync::Notify::new());
        self.pause_before_native = Some((ability, Arc::clone(&ready)));
        ready
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_native_pause(&mut self, ability: Option<&str>) -> bool {
        let Some((_, ready)) = self
            .pause_before_native
            .take_if(|(expected, _)| *expected == ability)
        else {
            return false;
        };
        ready.notify_one();
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pause_after_physical_for_test(
        &mut self,
        count: usize,
    ) -> Result<Arc<tokio::sync::Notify>, ()> {
        if count == 0 {
            return Err(());
        }
        let ready = Arc::new(tokio::sync::Notify::new());
        self.pause_after_physical = Some((count, Arc::clone(&ready)));
        Ok(ready)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_physical_pause_for_test(&mut self) {
        self.pause_after_physical = None;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_physical_pause(&mut self) -> bool {
        let Some((count, ready)) = self.pause_after_physical.as_mut() else {
            return false;
        };
        *count -= 1;
        if *count != 0 {
            return false;
        }
        ready.notify_one();
        self.pause_after_physical = None;
        true
    }
}
