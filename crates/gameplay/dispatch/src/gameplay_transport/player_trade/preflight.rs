//! Read-only trade admission preserves classified refusals and holder availability.
use super::*;

pub(in crate::gameplay_transport) async fn read_retry<T>(
    root: &crate::durability::DurabilityRoot,
    read: impl AsyncFnMut() -> Result<T, CheckError>,
) -> Result<T, ResultCode> {
    read_retry_detailed(root, read)
        .await
        .map_err(|outcome| outcome.code)
}

pub(super) async fn read_retry_detailed<T>(
    root: &crate::durability::DurabilityRoot,
    mut read: impl AsyncFnMut() -> Result<T, CheckError>,
) -> Result<T, CommandOutcome> {
    use super::super::{AdmissionRetryBudget, HOLDER_RETRY_FLOOR, connection::AdmissionRefusal};
    let mut budget = AdmissionRetryBudget::for_foreground_command(root)
        .map_err(|_| CommandOutcome::budget_exhausted())?;
    loop {
        match read().await {
            Ok(value) => return Ok(value),
            Err(CheckError::Unavailable) => {
                if !budget.retries_unavailable(AdmissionRefusal::Unavailable).await {
                    return Err(CommandOutcome::budget_exhausted());
                }
            }
            Err(CheckError::Changed) => {
                // A local fence can be busy because its holder needs storage. Yield
                // the storage priority and queue position before retrying the snapshot.
                drop(budget.waiter.take());
                drop(budget._foreground.take());
                let retry_at = tokio::time::Instant::now() + HOLDER_RETRY_FLOOR;
                if retry_at >= budget.deadline {
                    return Err(CommandOutcome::budget_exhausted());
                }
                tokio::time::sleep_until(retry_at).await;
                budget._foreground = Some(root.foreground_demand().map_err(|_| CommandOutcome::budget_exhausted())?);
            }
            Err(error) => return Err(error.into()),
        }
    }
}
