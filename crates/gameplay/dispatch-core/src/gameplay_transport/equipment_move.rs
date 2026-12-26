//! Core part of `gameplay_transport::equipment_move`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::timed_item_clock::ClockCheckpointError;

impl super::AdmissionRetryBudget<'_> {
    pub async fn retry_equipment_checkpoint<T>(
        &self,
        mut step: impl AsyncFnMut() -> Result<T, ClockCheckpointError>,
    ) -> super::CheckoutOutcome<T, ClockCheckpointError> {
        loop {
            let outcome = ClockCheckpointError::classify(step().await);
            if !matches!(outcome, super::CheckoutOutcome::Busy(_))
                || !self
                    .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                    .await
            {
                return outcome;
            }
        }
    }
}
