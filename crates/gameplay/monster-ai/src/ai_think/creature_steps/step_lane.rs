//! The pending creature steps of one Channel in deadline order.
//!
//! The rules are those of `OwnerTimerLane` for a `DEADLINE_STATE` family with one pending timer
//! per creature: the current owner fence and its stamp prove each schedule, equal deadlines keep
//! the order of their stamps, and a timer whose creature is gone never fires. The generic lane
//! reads its whole list for every call; a Channel's steps are thousands, so here each call reads
//! only the timer it is about.
use crate::foundation::{
    ExactActorRef, RuntimeScopeRefV1, RuntimeWorkStamp, ScopeOwnershipGeneration, ScopeRuntimeFence,
};
use std::collections::{BTreeMap, HashMap};

/// Deadline, stamp ordinal, call sequence.
type StepOrder = (u64, u64, u64);

/// What the owner does with the earliest due step.
pub(in crate::ai_think) enum DueStep {
    Fire,
    /// Leave it and look at the next one.
    Skip,
    /// Leave it and stop.
    Hold,
}

#[derive(Debug)]
pub(in crate::ai_think) struct StepLane {
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    rows: BTreeMap<StepOrder, ExactActorRef>,
    /// The one timer of each actor slot.
    held: HashMap<u32, StepOrder>,
    next_sequence: u64,
}

impl StepLane {
    pub(in crate::ai_think) fn new(
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
    ) -> Self {
        Self {
            scope,
            generation,
            rows: BTreeMap::new(),
            held: HashMap::new(),
            next_sequence: 0,
        }
    }

    #[cfg(test)]
    pub(in crate::ai_think) fn pending_len(&self) -> usize {
        self.rows.len()
    }

    pub(in crate::ai_think) fn cancel(&mut self, actor: ExactActorRef) {
        if let Some(order) = self.held.get(&actor.actor_local_id())
            && self.rows.get(order) == Some(&actor)
        {
            self.rows.remove(order);
            self.held.remove(&actor.actor_local_id());
        }
    }

    /// Schedules the creature's one step. `false` without a current owner proof, or while the
    /// creature already has one. A timer of an earlier creature of the same slot is dropped.
    pub(in crate::ai_think) fn schedule(
        &mut self,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        actor: ExactActorRef,
        due: u64,
    ) -> bool {
        if !fence.is_current_for_scope(self.scope, self.generation) || !fence.accepts_stamp(stamp) {
            return false;
        }
        let slot = actor.actor_local_id();
        if let Some(order) = self.held.get(&slot) {
            if self.rows.get(order) == Some(&actor) {
                return false;
            }
            self.rows.remove(order);
        }
        let order = (due, stamp.ordinal().get(), self.next_sequence);
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.rows.insert(order, actor);
        self.held.insert(slot, order);
        true
    }

    /// Takes the first step due by `through` that `decide` fires.
    pub(in crate::ai_think) fn take_due(
        &mut self,
        fence: &ScopeRuntimeFence,
        through: u64,
        is_current: impl Fn(ExactActorRef) -> bool,
        mut decide: impl FnMut(ExactActorRef) -> DueStep,
    ) -> Option<ExactActorRef> {
        if !fence.is_current_for_scope(self.scope, self.generation) {
            return None;
        }
        let mut gone = Vec::new();
        let mut fired = None;
        for (order, actor) in &self.rows {
            if order.0 > through {
                break;
            }
            if !is_current(*actor) {
                gone.push(*actor);
                continue;
            }
            match decide(*actor) {
                DueStep::Fire => {
                    fired = Some(*actor);
                    break;
                }
                DueStep::Skip => {}
                DueStep::Hold => break,
            }
        }
        for actor in gone.into_iter().chain(fired) {
            self.cancel(actor);
        }
        fired
    }
}
