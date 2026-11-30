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
    let budget = super::super::AdmissionRetryBudget::for_foreground_command(root)
        .map_err(|_| CommandOutcome::budget_exhausted())?;
    match budget
        .retry_unavailable(async || match read().await {
            Ok(value) => Ok(Ok(value)),
            Err(CheckError::Refused(reason)) => Ok(Err(reason.into())),
            Err(CheckError::Caused(outcome)) => Ok(Err(outcome)),
            Err(CheckError::Unavailable) => {
                Err(super::super::connection::AdmissionRefusal::Unavailable)
            }
        })
        .await
    {
        Ok(result) => result,
        Err(_) => Err(CommandOutcome::budget_exhausted()),
    }
}

/// Keep the exact request available across transient holder and PostgreSQL contention.
pub(super) struct TradeStorageRetry<'root>(super::super::AdmissionRetryBudget<'root>);

impl<'root> TradeStorageRetry<'root> {
    pub(super) fn new(
        root: &'root crate::durability::DurabilityRoot,
    ) -> Result<Self, crate::durability::DurabilityError> {
        super::super::AdmissionRetryBudget::for_foreground_command(root).map(Self)
    }

    pub(super) fn retryable(error: &crate::durability::DurabilityError) -> bool {
        use crate::durability::{DurabilityError, SqlxFailureClass};
        matches!(
            error,
            DurabilityError::RootUnavailable
                | DurabilityError::Database(SqlxFailureClass::RetryableStatement)
        )
    }

    pub(super) async fn run<T: Send, F>(
        &self,
        mut step: impl FnMut() -> F + Send,
    ) -> Result<T, crate::durability::DurabilityError>
    where
        F: std::future::Future<Output = Result<T, crate::durability::DurabilityError>> + Send,
    {
        use super::super::connection::AdmissionRefusal;

        loop {
            let result = step().await;
            if !result.as_ref().is_err_and(Self::retryable)
                || !self
                    .0
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
            {
                return result;
            }
        }
    }
}
