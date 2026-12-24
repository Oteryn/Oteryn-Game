//! One transaction for a whole save, over the ordinary semantic pass.
use super::super::db::{
    DurabilityRoot, HolderCommitError, IssuedSemanticPass, begin_semantic_transaction,
    begin_type2_transaction, commit_holder_transaction, holder_wait_forbidden,
};
use super::super::item_mint_audit::Type2Transaction;
use super::super::spell_owner_commit::{SpellLane, SpellLanePermit};
use super::super::{DurabilityError, HolderBusy};
use sqlx::{Postgres, Transaction};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// How the transaction ended.
#[derive(Debug)]
pub(super) enum PassOutcome<T> {
    /// PostgreSQL acknowledged the COMMIT.
    Committed(T),
    /// Nothing was written and nothing can appear later.
    Refused(DurabilityError),
    /// The COMMIT was sent and its answer is not known.
    Unknown,
}

/// The statements of one save. It neither commits nor rolls back.
pub(super) type PassFuture<'t, T> =
    Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>;

struct Run<T, F> {
    operation: Option<F>,
    commit_sent: bool,
    committed: Option<T>,
}

/// Wait in turn, BEGIN, `operation`, COMMIT. `deadline` bounds all of it.
pub(super) async fn run<T, F>(
    root: &DurabilityRoot,
    deadline: Instant,
    operation: F,
) -> PassOutcome<T>
where
    T: Send + 'static,
    F: for<'t, 'c> FnOnce(&'t mut Transaction<'c, Postgres>) -> PassFuture<'t, T> + Send + 'static,
{
    if holder_wait_forbidden() {
        return PassOutcome::Refused(DurabilityError::HolderBusy(HolderBusy(())));
    }
    let pass = match root.issue_ready_semantic_pass_by(deadline).await {
        Ok(pass) => pass,
        Err(error) => return PassOutcome::Refused(error),
    };
    let mut run = Run {
        operation: Some(operation),
        commit_sent: false,
        committed: None,
    };
    let ended = pass
        .run_with_context(&mut run, |holder, deadline, run| {
            Box::pin(async move {
                let Some(operation) = run.operation.take() else {
                    return Err(DurabilityError::RootTaskFailed);
                };
                let mut transaction = begin_semantic_transaction(holder, deadline).await?;
                let value = operation(&mut transaction).await?;
                run.commit_sent = true;
                match commit_holder_transaction(transaction, deadline).await {
                    Ok(()) => {
                        run.committed = Some(value);
                        Ok(())
                    }
                    Err(HolderCommitError::BeforeCommit(error)) => {
                        run.commit_sent = false;
                        Err(error)
                    }
                    Err(error) => Err(error.into()),
                }
            })
        })
        .await;
    outcome(run.commit_sent, run.committed, ended)
}

/// Longest wait for a returned connection before the lane is asked for again.
const RETURN_POLL: Duration = Duration::from_millis(20);

/// As [`run`], for a save with item actions: BEGIN takes the audit fence that every item writer
/// takes. With a `lane` its permit lives from before BEGIN until the transaction has ended.
///
/// Nobody waits for a connection while he has the lane, and nobody waits for the lane while he
/// has a connection: the players who hold the lane need one. So a busy root gives the lane back,
/// and both are tried again.
pub(super) async fn run_items<T, F>(
    root: &DurabilityRoot,
    lane: Option<&SpellLane>,
    deadline: Instant,
    operation: F,
) -> PassOutcome<T>
where
    T: Send + 'static,
    F: for<'t, 'c> FnOnce(
            &'t mut Type2Transaction<'c>,
            Option<Arc<SpellLanePermit>>,
        ) -> PassFuture<'t, T>
        + Send
        + 'static,
{
    if holder_wait_forbidden() {
        return PassOutcome::Refused(DurabilityError::HolderBusy(HolderBusy(())));
    }
    let (pass, permit) = match lane {
        None => match root.issue_ready_semantic_pass_by(deadline).await {
            Ok(pass) => (pass, None),
            Err(error) => return PassOutcome::Refused(error),
        },
        Some(lane) => match pass_under(root, lane, deadline).await {
            Ok((pass, permit)) => (pass, Some(Arc::new(permit))),
            Err(error) => return PassOutcome::Refused(error),
        },
    };
    let mut run = Run {
        operation: Some(operation),
        commit_sent: false,
        committed: None,
    };
    let own = permit.clone();
    let ended = pass
        .run_with_context(&mut run, move |holder, deadline, run| {
            Box::pin(async move {
                let Some(operation) = run.operation.take() else {
                    return Err(DurabilityError::RootTaskFailed);
                };
                let mut transaction = begin_type2_transaction(holder, deadline).await?;
                let value = operation(&mut transaction, own).await?;
                run.commit_sent = true;
                match commit_holder_transaction(transaction.into_inner(), deadline).await {
                    Ok(()) => {
                        run.committed = Some(value);
                        Ok(())
                    }
                    Err(HolderCommitError::BeforeCommit(error)) => {
                        run.commit_sent = false;
                        Err(error)
                    }
                    Err(error) => Err(error.into()),
                }
            })
        })
        .await;
    drop(permit);
    outcome(run.commit_sent, run.committed, ended)
}

/// The lane and then a free connection. An unresolved commit of a spell keeps the lane until the
/// next command or clock of the Channel has resolved it. Nothing was started then.
async fn pass_under(
    root: &DurabilityRoot,
    lane: &SpellLane,
    deadline: Instant,
) -> Result<(IssuedSemanticPass, SpellLanePermit), DurabilityError> {
    loop {
        let Ok(Ok(permit)) = tokio::time::timeout_at(deadline, lane.acquire()).await else {
            return Err(DurabilityError::HolderBusy(HolderBusy(())));
        };
        match root.try_issue_semantic_pass_by(deadline) {
            Ok(pass) => return Ok((pass, permit)),
            Err(error) if error.is_holder_unavailable() && Instant::now() < deadline => {}
            Err(error) => return Err(error),
        }
        drop(permit);
        let now = Instant::now();
        root.wait_holder_retry(now, (now + RETURN_POLL).min(deadline))
            .await;
    }
}

fn outcome<T>(
    commit_sent: bool,
    committed: Option<T>,
    ended: Result<(), DurabilityError>,
) -> PassOutcome<T> {
    // An acknowledged COMMIT stays one when the return of the connection fails after it.
    if let Some(value) = committed {
        return PassOutcome::Committed(value);
    }
    match ended {
        Err(
            error @ (DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout),
        ) => PassOutcome::Refused(error),
        Err(error) if !commit_sent => PassOutcome::Refused(error),
        _ => PassOutcome::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_commit_without_an_answer_is_unknown() {
        assert!(matches!(
            outcome::<()>(false, None, Err(DurabilityError::RootPassDeadlineExceeded)),
            PassOutcome::Refused(DurabilityError::RootPassDeadlineExceeded)
        ));
        assert!(matches!(
            outcome::<()>(true, None, Err(DurabilityError::CommitRejected)),
            PassOutcome::Refused(DurabilityError::CommitRejected)
        ));
        for error in [
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::RootPassDeadlineExceeded,
        ] {
            assert!(matches!(
                outcome::<()>(true, None, Err(error)),
                PassOutcome::Unknown
            ));
        }
        assert!(matches!(
            outcome(true, Some(7), Err(DurabilityError::InvalidStoredState)),
            PassOutcome::Committed(7)
        ));
    }
}
