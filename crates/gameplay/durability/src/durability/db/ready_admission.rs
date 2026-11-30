//! Bounded admission for foreground owners between separate semantic passes.
use super::{
    DurabilityError, DurabilityRoot, HOLDER_RETURN_POLL, IssuedSemanticPass, ROOT_RECOVERY_WINDOW,
};
use crate::durability::SqlxFailureClass;
use tokio::time::Instant;

impl DurabilityRoot {
    /// Recover or wait for the holder before issuing work. A previous successful
    /// pass can retire its connection during cleanup. Maintenance remains the
    /// only connector, and the issued pass keeps its ordinary independent budget.
    pub async fn issue_ready_semantic_pass(&self) -> Result<IssuedSemanticPass, DurabilityError> {
        self.issue_ready_semantic_pass_with_budget(None).await
    }

    /// Wait for the same foreground holder under an existing operation deadline.
    pub(in crate::durability) async fn issue_ready_semantic_pass_by(
        &self,
        deadline: Instant,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        self.issue_ready_semantic_pass_with_budget(Some(deadline)).await
    }

    async fn issue_ready_semantic_pass_with_budget(
        &self,
        budget: Option<Instant>,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let _foreground = self.foreground_demand()?;
        let recovery_deadline = Instant::now() + ROOT_RECOVERY_WINDOW;
        let deadline = budget.map_or(recovery_deadline, |end| end.min(recovery_deadline));
        // From the first refusal on, a returned holder goes to this owner before owners
        // refused later (see `HolderWaiter`).
        let mut waiter = None;
        loop {
            if self.pool.is_closed() {
                return Err(DurabilityError::RootUnavailable);
            }
            if tokio::time::Instant::now() >= deadline {
                self.request_ready();
                return Err(DurabilityError::RootUnavailable);
            }
            let pass = match budget {
                Some(end) => self.try_issue_semantic_pass_by(end),
                None => self.try_issue_semantic_pass(),
            };
            match pass {
                Ok(pass) => return Ok(pass),
                Err(DurabilityError::RootUnavailable) => {}
                Err(error) => return Err(error),
            }
            let _ = waiter.get_or_insert_with(|| self.holder_waiter());
            // A live holder, busy or kept for an older owner: wait for this owner's turn.
            let now = tokio::time::Instant::now();
            if self
                .wait_holder_turn(now, (now + HOLDER_RETURN_POLL).min(deadline))
                .await
            {
                continue;
            }
            match tokio::time::timeout_at(deadline, self.await_ready()).await {
                Ok(Ok(()))
                | Ok(Err(DurabilityError::RootUnavailable))
                | Ok(Err(DurabilityError::Database(SqlxFailureClass::Pool))) => {}
                Ok(Err(error)) => return Err(error),
                Err(_) => {
                    // Cancelling maintenance must not lose its recovery demand.
                    self.request_ready();
                    return Err(DurabilityError::RootUnavailable);
                }
            }
            tokio::task::yield_now().await;
        }
    }
}
