//! Bounded admission for foreground owners between separate semantic passes.
use super::{
    DurabilityError, DurabilityRoot, HOLDER_RETURN_POLL, IssuedSemanticPass, ROOT_RECOVERY_WINDOW,
    Site, holder_deadline, holder_wait_forbidden,
};
use crate::durability::SqlxFailureClass;
use std::{future::Future, panic::Location};
use tokio::time::Instant;

impl DurabilityRoot {
    /// Recover or wait for the holder before issuing work. A previous successful
    /// pass can retire its connection during cleanup. Maintenance remains the
    /// only connector, and the issued pass keeps its ordinary independent budget.
    #[track_caller]
    pub fn issue_ready_semantic_pass(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_ready_semantic_pass_at(Location::caller(), None, None)
    }

    /// Wait for the same foreground holder under an existing operation deadline.
    #[track_caller]
    pub(in crate::durability) fn issue_ready_semantic_pass_by(
        &self,
        deadline: Instant,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_ready_semantic_pass_at(Location::caller(), Some(deadline), None)
    }

    #[track_caller]
    pub(in crate::durability) fn issue_ready_premium_pass(
        &self,
        started: Instant,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        self.issue_ready_semantic_pass_at(Location::caller(), None, Some(started))
    }

    pub(super) async fn issue_ready_semantic_pass_at(
        &self,
        caller: Site,
        budget: Option<Instant>,
        premium_started: Option<Instant>,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let _foreground = self.foreground_demand()?;
        let recovery_deadline = Instant::now() + ROOT_RECOVERY_WINDOW;
        let cutoff = budget
            .into_iter()
            .chain(super::pass_issuance_deadline())
            .min();
        let deadline = cutoff
            .into_iter()
            .chain(holder_deadline())
            .fold(recovery_deadline, Instant::min);
        // From the first refusal on, a returned holder goes to this owner before owners
        // refused later (see `HolderWaiter`).
        let mut waiter = None;
        let mut attempt = 1_u32;
        loop {
            if self.pool.is_closed() {
                return Err(DurabilityError::RootNotReady);
            }
            if cutoff.is_some_and(|cutoff| Instant::now() >= cutoff) {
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
                Ok(pass) => return Ok(pass),
                Err(error) if error.is_holder_unavailable() && !holder_wait_forbidden() => {}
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
