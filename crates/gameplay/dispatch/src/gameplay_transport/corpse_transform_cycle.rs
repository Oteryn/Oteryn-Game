//! The exact corpse deadline clock, polled alongside the node's ordinary source sweep.
use super::{ComposedFreshAdmission, operator_event, source_item_cycle::DeadlineChange};
use crate::durability::{
    DurabilityError,
    spell_item_transaction::{CorpseTransformCommit, SpellItemError},
};
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use oteryn_foundation::CancellationToken;
use std::time::Duration;
use tokio::time::{Instant, sleep_until};

const TICK: Duration = Duration::from_millis(50);
// Recovery and new corpse mints are discovered before their first authored stage
// (10 seconds). A discovered stage gets its own wake at the database deadline.
const DISCOVERY_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TimedWorkDeferral {
    Holder,
    Other(&'static str),
}

impl TimedWorkDeferral {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Holder => "holder_unavailable",
            Self::Other(reason) => reason,
        }
    }
}

impl From<DurabilityError> for TimedWorkDeferral {
    fn from(error: DurabilityError) -> Self {
        Self::from(SpellItemError::Durability(error))
    }
}

impl From<SpellItemError> for TimedWorkDeferral {
    fn from(error: SpellItemError) -> Self {
        use DurabilityError::*;
        match error {
            SpellItemError::Durability(RootUnavailable) => Self::Holder,
            SpellItemError::Durability(RootPassDeadlineExceeded | CommitTransactionTimeout) => {
                Self::Other("database_timeout")
            }
            SpellItemError::Durability(CommitOutcomeUnknown) => {
                Self::Other("commit_outcome_unknown")
            }
            SpellItemError::Rejected(_) => Self::Other("scope_or_custody_rejected"),
            SpellItemError::Database(sqlx::Error::Database(error))
                if error.code().as_deref() == Some("55P03") =>
            {
                Self::Other("database_lock_busy")
            }
            SpellItemError::Database(sqlx::Error::Database(error))
                if error.code().as_deref() == Some("57014") =>
            {
                Self::Other("database_timeout")
            }
            _ => Self::Other("database_error"),
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn run_corpse_transform_cycle(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
        stop: &CancellationToken,
    ) {
        let mut discovery = Instant::now();
        let mut due = None;
        let mut check_due_on_return = false;
        let mut waiter = None;
        let mut due_demand = None;
        let mut retry = 0_u64;
        while !stop.is_cancelled() {
            let started = Instant::now();
            let attempt = if check_due_on_return || due.is_some_and(|due| due <= started) {
                match self.try_commit_corpse_transform(scope, generation).await {
                    Ok(committed) => {
                        // The projection is invalidated in the writer path. This
                        // event measures the SQL COMMIT ack, independent of broadcast.
                        if let Some(committed) = committed {
                            operator_event(&format!(
                                "event=corpse_decay_committed phase=transform item={} stage={} lateness_ms={} retry={retry}",
                                committed.item, committed.definition, committed.lateness_ms,
                            ));
                            discovery = Instant::now();
                        } else {
                            // A concurrent recovery or an empty deadline hint.
                            discovery = Instant::now() + TICK;
                        }
                        due = None;
                        check_due_on_return = false;
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            } else {
                // Discovery only reads a durable wake hint and holds no runtime or lane.
                match self
                    .root
                    .with_periodic_lock_budget(self.root.next_corpse_transform(
                        self.character,
                        scope,
                        generation,
                    ))
                    .await
                {
                    Ok(delay) => {
                        let now = Instant::now();
                        due = delay.map(|delay| now + delay);
                        discovery = now + DISCOVERY_INTERVAL;
                        // An already-due stage discovered at startup can use
                        // the same return, without another timer or checkout race.
                        if delay.is_some_and(|delay| delay.is_zero()) {
                            continue;
                        }
                        Ok(())
                    }
                    Err(error) => Err(TimedWorkDeferral::from(error)),
                }
            };

            match attempt {
                Ok(()) => {
                    waiter = None;
                    due_demand = None;
                    retry = 0;
                    let wake = due.map_or(discovery, |due| due.min(discovery));
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = sleep_until(wake) => {}
                    }
                }
                Err(deferral) => {
                    operator_event(&format!(
                        "event=corpse_decay_deferred phase=transform reason={} retry={retry}",
                        deferral.reason()
                    ));
                    retry = retry.saturating_add(1);
                    let now = Instant::now();
                    if deferral == TimedWorkDeferral::Holder {
                        // A deadline can pass while even discovery is waiting for
                        // the holder. On return check eligibility and write in one
                        // scoped pass, with the due time re-proved by PostgreSQL.
                        check_due_on_return = true;
                        if waiter.is_none() {
                            waiter = self.root.holder_waiter();
                        }
                        if due_demand.is_none() {
                            // Apply ordinary foreground preference only while
                            // checking a missed deadline after a holder refusal.
                            due_demand = self.root.foreground_demand().ok();
                        }
                        // Await a real holder return as a bounded FIFO owner.
                        // There is no runtime, state or spell lane guard here.
                        tokio::select! {
                            () = stop.cancelled() => return,
                            ready = self.root.wait_holder_turn(now, now + TICK) => {
                                if ready {
                                    continue;
                                }
                            }
                        }
                    }
                    waiter = None;
                    due_demand = None;
                    let wake = due
                        .filter(|due| *due > now)
                        .map_or(now + TICK, |due| due.min(now + TICK));
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = sleep_until(wake) => {}
                    }
                }
            }
        }
    }

    pub(super) fn try_timed_spell_lane(
        &self,
    ) -> Result<crate::durability::spell_owner_commit::SpellLanePermit, TimedWorkDeferral> {
        // Keep the FIFO ticket only for a possible immediate checkout. Leave
        // parked work for the normal spell owner; it may need the holder itself.
        let permit = self
            .spell_lane
            .try_acquire()
            .ok_or(TimedWorkDeferral::Other("spell_lane_busy"))?
            .map_err(|_| TimedWorkDeferral::Other("spell_commit_unresolved"))?;
        Ok(permit)
    }

    pub(super) fn assert_timed_spell_state(
        &self,
        states: &super::actor_spell::ChannelSpellStates,
    ) -> Result<(), TimedWorkDeferral> {
        if states.primal_callbacks.needs_step_resolution()
            || states.spite_steps.needs_resolution()
            || !states.cloak_blood_steps.is_empty()
            || self.states.player_trades.needs_resolution()
        {
            return Err(TimedWorkDeferral::Other("spell_resolution_pending"));
        }
        Ok(())
    }

    pub(super) fn assert_timed_source_map(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        source: &crate::content::native_gameplay::NativeGameplayState,
    ) -> Result<(), TimedWorkDeferral> {
        if let Some(room) = self.source_map_initialization_room() {
            use crate::spell::source_map_initialization::CurrentNativeMapInitialization;
            let ready = match runtime.binding().runtime_scope() {
                RuntimeScopeRefV1::Instance { .. } => {
                    CurrentNativeMapInitialization::qualify_static_instance(runtime, room, source)
                        .is_ok()
                }
                _ => CurrentNativeMapInitialization::qualify_current_binding(runtime, room, source)
                    .is_ok_and(|binding| states.source_map_initialized.as_ref() == Some(&binding)),
            };
            if !ready {
                return Err(TimedWorkDeferral::Other("source_map_not_ready"));
            }
        }
        Ok(())
    }

    async fn try_commit_corpse_transform(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<Option<CorpseTransformCommit>, TimedWorkDeferral> {
        let permit = self.try_timed_spell_lane()?;
        let runtime = self
            .runtime
            .try_lock()
            .map_err(|_| TimedWorkDeferral::Other("runtime_busy"))?;
        let Some(source) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Err(TimedWorkDeferral::Other("source_unavailable"));
        };
        if runtime.owner_fence().is_err()
            || runtime.binding().runtime_scope() != scope
            || runtime.binding().scope_generation().get() != generation
            || source.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return Err(TimedWorkDeferral::Other("scope_owner_unavailable"));
        }
        {
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| TimedWorkDeferral::Other("spell_state_busy"))?;
            self.assert_timed_spell_state(&states)?;
            self.assert_timed_source_map(&runtime, &states, source)?;
        }

        let mut change = DeadlineChange {
            ground: super::loop_move::GroundChange(Some(&self.states.loop_ground)),
            inventory: Some(&self.states.item_deadline_epoch),
        };
        let result = self
            .root
            .with_periodic_lock_budget(self.root.commit_due_corpse_transform(
                &permit,
                self.character,
                self.holder,
                scope,
                generation,
            ))
            .await
            .map_err(TimedWorkDeferral::from);
        if matches!(result, Ok(None) | Err(TimedWorkDeferral::Holder)) {
            change.ground.0 = None;
            change.inventory = None;
        }
        drop(change);
        drop(runtime);
        result
    }
}
