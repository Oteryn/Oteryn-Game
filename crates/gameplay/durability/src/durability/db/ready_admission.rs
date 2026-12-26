//! Bounded admission for foreground owners between separate semantic passes.
use super::{
    DurabilityError, DurabilityRoot, HOLDER_RETURN_POLL, HolderPlace, IssuedSemanticPass,
    ROOT_RECOVERY_WINDOW, Site, holder_deadline, holder_metrics::Tag, holder_queue,
    holder_wait_forbidden, pass_locks::PassKeys,
};
use crate::durability::SqlxFailureClass;
use std::{cell::Cell, future::Future, panic::Location, time::Duration};
use tokio::time::Instant;

/// How long an owner that repeats its own work waits for its turn at the holder.
const OWNER_TURN: Duration = Duration::from_millis(250);

/// How long the confirmed payment of a player's command waits for its turn. The player repeats a
/// refused one by hand, so it keeps its place in the holder order over several passes of others.
const PAYMENT_TURN: Duration = Duration::from_secs(1);

/// The turn of an ordinary owner. A command that already wrote in this attempt is never repeated,
/// so a refused later pass would leave it half done and answer the player wrongly: that pass
/// waits like a payment. The command's own deadline bounds both.
fn owner_turn() -> Duration {
    if super::attempt_cannot_repeat() && !holder_queue::is_background() {
        PAYMENT_TURN
    } else {
        OWNER_TURN
    }
}

struct StepTurns {
    until: Instant,
    refused: Cell<Option<Site>>,
}

tokio::task_local! {
    static STEP_TURNS: StepTurns;
}

impl DurabilityRoot {
    /// A place in the holder order for a job that waits over several separate operations; each
    /// of them runs under [`Self::attend_holder_place`]. `None` when the queue is full.
    pub fn holder_place(&self) -> Option<HolderPlace> {
        HolderPlace::take(&self.holder_queue, &self.recovery.readiness)
    }

    /// Runs `work` as the owner of `place`, which waits for the holder until `until`. The place
    /// stays afterwards, also after a cancelled `work`, and keeps nobody from the holder until
    /// it is attended again.
    pub async fn attend_holder_place<F: Future>(
        &self,
        place: &HolderPlace,
        until: Instant,
        work: F,
    ) -> F::Output {
        let _attended = place.attend(until);
        holder_queue::spawned_for(place.owner(), work).await
    }

    /// Runs work made of many single attempts, such as one kill settlement, so that a step a
    /// busy holder refuses waits for the holder and is tried again by itself until `until`,
    /// instead of failing the whole work back to its first step. The caller holds a
    /// [`super::HolderWaiter`], which keeps this owner's place between the steps. Also returns
    /// the step that found the holder busy at the end of that time.
    pub async fn with_step_turns<F: Future>(until: Instant, work: F) -> (F::Output, Option<Site>) {
        let turns = StepTurns {
            until,
            refused: Cell::new(None),
        };
        STEP_TURNS
            .scope(turns, async {
                let output = Box::pin(work).await;
                (output, STEP_TURNS.with(|turns| turns.refused.get()))
            })
            .await
    }

    /// Waits until a step refused by a busy holder can be tried again. `false` outside
    /// [`Self::with_step_turns`], after its time, without a holder ticket and without a live
    /// holder. Unlike [`Self::wait_holder_turn`] it also waits while this owner holds the spell
    /// lane, which a settlement holds from its first step to its last; that wait is bounded by
    /// the same time. The caller holds no runtime lock and no holder pass.
    pub async fn wait_step_turn(&self, step: Site) -> bool {
        let Ok(until) = STEP_TURNS.try_with(|turns| turns.until) else {
            return false;
        };
        let now = Instant::now();
        let turn = now < until
            && self.has_holder_waiter()
            && self
                .wait_turn_of(
                    holder_queue::current_owner(),
                    now,
                    (now + HOLDER_RETURN_POLL).min(until),
                )
                .await;
        tokio::task::yield_now().await;
        if turn && Instant::now() < until {
            return true;
        }
        STEP_TURNS.with(|turns| turns.refused.set(Some(step)));
        false
    }

    /// A single attempt; inside [`Self::with_step_turns`] a refused one is repeated.
    #[track_caller]
    pub(in crate::durability) fn issue_step_pass(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        let step = Location::caller();
        self.retry_step(step, move || self.try_issue_semantic_pass_at(step))
    }

    /// [`Self::issue_step_pass`] for a pass measured under `tag`.
    #[track_caller]
    pub(in crate::durability) fn issue_tagged_step_pass(
        &self,
        tag: Tag,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        let step = Location::caller();
        self.retry_step(step, move || self.issue_tagged_semantic_pass(tag, step))
    }

    async fn retry_step(
        &self,
        step: Site,
        attempt: impl Fn() -> Result<IssuedSemanticPass, DurabilityError>,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        loop {
            match attempt() {
                Err(error) if error.is_holder_unavailable() => {
                    if !self.wait_step_turn(step).await {
                        return Err(error);
                    }
                }
                issued => return issued,
            }
        }
    }

    /// Recover or wait for the holder before issuing work. A previous successful
    /// pass can retire its connection during cleanup. Maintenance remains the
    /// only connector, and the issued pass keeps its ordinary independent budget.
    #[track_caller]
    pub fn issue_ready_semantic_pass(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_ready_semantic_pass_at(Location::caller(), None, None, None)
    }

    /// Wait for the same foreground holder under an existing operation deadline.
    #[track_caller]
    pub(in crate::durability) fn issue_ready_semantic_pass_by(
        &self,
        deadline: Instant,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_ready_semantic_pass_at(Location::caller(), Some(deadline), None, None)
    }

    /// A short turn for an owner that repeats refused work on its own cadence. A single
    /// attempt takes no place in the holder order, so on a busy Channel owners that wait can
    /// refuse it every time. Background work keeps its own arbitration and one attempt. The
    /// turn bounds the wait only; the pass keeps its ordinary budget. See [`owner_turn`] for a
    /// command that already wrote.
    #[track_caller]
    pub(in crate::durability) fn issue_semantic_pass_in_turn(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_in_turn_at(Location::caller(), None)
    }

    /// [`Self::issue_semantic_pass_in_turn`] for the one transaction of a paid NPC service: see
    /// [`PAYMENT_TURN`].
    #[track_caller]
    pub(in crate::durability) fn issue_payment_pass(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        let turn = Instant::now() + PAYMENT_TURN;
        self.issue_ready_semantic_pass_at(Location::caller(), None, None, Some(turn))
    }

    /// [`Self::issue_semantic_pass_in_turn`] for a pass that names its owners. It locks and
    /// writes rows of nobody else (see [`Self::issue_owned_pass`]).
    #[track_caller]
    pub(in crate::durability) fn issue_owned_pass_in_turn(
        &self,
        keys: PassKeys,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_in_turn_at(Location::caller(), Some(keys))
    }

    pub(super) async fn issue_in_turn_at(
        &self,
        caller: Site,
        keys: Option<PassKeys>,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let lanes = self.has_write_lanes();
        loop {
            let issued = if let Some(keys) = keys.as_ref().filter(|_| lanes) {
                let turn = Instant::now() + owner_turn();
                Box::pin(self.issue_lane_pass_in_turn(keys.clone(), turn, caller)).await
            } else if super::holder_queue::is_background() {
                self.try_issue_semantic_pass_at(caller)
            } else {
                let turn = Instant::now() + owner_turn();
                self.issue_ready_semantic_pass_at(caller, None, None, Some(turn))
                    .await
            };
            // A step of a settlement goes on waiting until the time of the settlement.
            let refused = matches!(&issued, Err(error) if error.is_holder_unavailable());
            if !refused || !self.wait_step_turn(caller).await {
                return match keys {
                    Some(keys) if !lanes => issued.map(|pass| pass.of_owners(keys)),
                    _ => issued,
                };
            }
        }
    }

    #[track_caller]
    pub(in crate::durability) fn issue_ready_premium_pass(
        &self,
        started: Instant,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_ready_semantic_pass_at(Location::caller(), None, Some(started), None)
    }

    pub(super) async fn issue_ready_semantic_pass_at(
        &self,
        caller: Site,
        budget: Option<Instant>,
        premium_started: Option<Instant>,
        turn: Option<Instant>,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let _foreground = self.foreground_demand()?;
        let recovery_deadline = Instant::now() + ROOT_RECOVERY_WINDOW;
        let cutoff = budget
            .into_iter()
            .chain(turn)
            .chain(super::pass_issuance_deadline())
            .min();
        let deadline = cutoff
            .into_iter()
            .chain(holder_deadline())
            .fold(recovery_deadline, Instant::min);
        // From the first refusal on, a returned holder goes to this owner before owners
        // refused later (see `HolderWaiter`).
        let mut waiter = None;
        let waiting = super::write_figures::Waiting::begin();
        let mut attempt = 1_u32;
        loop {
            if self.pool.is_closed() {
                return Err(DurabilityError::RootNotReady);
            }
            if cutoff.is_some_and(|cutoff| Instant::now() >= cutoff) {
                // The turn ended before an attempt: a refused request like any other.
                super::note_holder_use(None);
                self.request_ready();
                return Err(DurabilityError::RootNotReady);
            }
            let pass = match budget {
                Some(end) => self.try_issue_semantic_pass_by_at(end, caller),
                None => self.try_issue_semantic_pass_at(caller),
            };
            if let Some(started) = premium_started {
                attempt = attempt.saturating_add(1);
                self.premium_checkout_attempt(attempt, started.elapsed(), pass.is_ok());
            }
            match pass {
                Ok(pass) => {
                    waiting.served();
                    return Ok(pass);
                }
                Err(error) if error.is_holder_unavailable() && !holder_wait_forbidden() => {}
                Err(error) if error.is_holder_unavailable() => {
                    if self.wait_step_turn(caller).await {
                        continue;
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
            // The holder deadline bounds waits: an idle holder is still taken after it.
            if Instant::now() >= deadline {
                self.request_ready();
                return Err(DurabilityError::RootNotReady);
            }
            let _ = waiter.get_or_insert_with(|| self.holder_waiter_by(deadline));
            // A live holder, busy or kept for an older owner: wait for this owner's turn.
            let now = tokio::time::Instant::now();
            if self
                .wait_holder_turn(now, (now + HOLDER_RETURN_POLL).min(deadline))
                .await
            {
                continue;
            }
            match tokio::time::timeout_at(deadline, self.await_ready()).await {
                Ok(Ok(())) | Ok(Err(DurabilityError::Database(SqlxFailureClass::Pool))) => {}
                Ok(Err(error)) if error.is_holder_unavailable() => {}
                Ok(Err(error)) => return Err(error),
                Err(_) => {
                    // Cancelling maintenance must not lose its recovery demand.
                    self.request_ready();
                    return Err(DurabilityError::RootNotReady);
                }
            }
            tokio::task::yield_now().await;
        }
    }
}
