//! Writer passes of the publishers that feed Platform from durable outboxes.
use super::{
    DB_PASS_DEADLINE, DIAGNOSTIC_PROCESS, DurabilityError, DurabilityRoot, IssuedSemanticPass,
    read_pool::answer_look,
};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::durability::{CheckoutOutcome, SqlxFailureClass};
use sqlx::{Postgres, Transaction};
use std::{future::Future, panic::Location, pin::Pin, time::Duration};
use tokio::time::Instant;

/// How long a publisher waits for its turn on a busy holder.
const PUBLISHER_HOLDER_WAIT: Duration = Duration::from_secs(1);

impl DurabilityRoot {
    /// A pass for a publisher step, such as clearing what the peer accepted. A no-wait pass
    /// loses every time on a busy node, and the feed then stops. The publisher waits once,
    /// behind earlier owners, without adding foreground demand; the wait and the pass together
    /// stay within [`DB_PASS_DEADLINE`]. No SQL has been issued when this fails. Publishers are
    /// polled beside other loops on one task, so the wait has its own ticket.
    #[track_caller]
    pub(in crate::durability) fn issue_publisher_pass(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> {
        let caller = Location::caller();
        Self::with_holder_owner(async move {
            let busy = match self.checkout_semantic_pass_at(caller).checkout_outcome() {
                CheckoutOutcome::Acquired(pass) => return Ok(pass),
                CheckoutOutcome::Failed(error) => return Err(error),
                CheckoutOutcome::Busy(busy) => busy,
            };
            let now = Instant::now();
            let latest = now + PUBLISHER_HOLDER_WAIT;
            let Some(_ticket) = self.holder_waiter_by(latest) else {
                return Err(DurabilityError::HolderBusy(busy));
            };
            if !self.wait_holder_turn(now, latest).await {
                return Err(DurabilityError::HolderBusy(busy));
            }
            self.try_issue_semantic_pass_by_at(now + DB_PASS_DEADLINE, caller)
                .map_err(|error| match error {
                    DurabilityError::RootNotReady => DurabilityError::HolderBusy(busy),
                    error => error,
                })
        })
    }

    /// What a publisher step reads: a look, or on a root without read connections the pass of
    /// [`Self::issue_publisher_pass`], so a busy node does not stop the feed.
    pub(in crate::durability) async fn run_publisher_look<T, F>(
        &self,
        recovery: CharacterRecoveryFenceV1,
        look: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        if self.has_read_connections() {
            return self.run_look_in_turn(recovery, look).await;
        }
        self.issue_publisher_pass()
            .await?
            .run(move |holder, deadline| {
                Box::pin(answer_look(holder, deadline, Some(recovery), look))
            })
            .await
    }
}

/// The failure class of a publisher's store step, without any database text.
pub(in crate::durability) fn publisher_failure(error: &DurabilityError) -> &'static str {
    match error {
        DurabilityError::HolderBusy(_) => "holder_busy",
        DurabilityError::RootNotReady => "root_not_ready",
        DurabilityError::RootPassDeadlineExceeded => "deadline",
        DurabilityError::Database(SqlxFailureClass::RetryableStatement) => "statement_cancelled",
        DurabilityError::Database(_) => "database",
        DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout => {
            "commit_refused"
        }
        DurabilityError::CommitOutcomeUnknown => "commit_unknown",
        DurabilityError::Unavailable => "unavailable",
        DurabilityError::InvalidStoredState => "invalid_stored_state",
        _ => "other",
    }
}

/// A publisher drops the error of its store step and tries again later, so report it here.
pub(in crate::durability) fn report_publisher_failure(
    publisher: &'static str,
    operation: &'static str,
    reason: &'static str,
) {
    use oteryn_error_codes::{FieldValue::Token, Level, Line};
    oteryn_error_codes::emit(
        DIAGNOSTIC_PROCESS,
        &Line::new(Level::Warn, "durability", "publisher_store_failed")
            .field("publisher", Token(publisher))
            .field("operation", Token(operation))
            .field("reason", Token(reason)),
    );
}
