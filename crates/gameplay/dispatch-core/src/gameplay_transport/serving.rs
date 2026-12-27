//! Core part of `gameplay_transport::serving`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmissionRefusal;
use super::{AdmissionRetryBudget, checkout_outcome};
use crate::durability::DurabilityError;

/// Constructed only here after the listener and physical owner jobs have joined
/// (or been dropped) and the shared input gate has drained. A disabled ready
/// guard or a source-cycle cancellation alone cannot construct this proof.
pub struct QuiescedKillOwners(pub ());

/// A startup read that ended without an answer, and not because the answer is bad: a holder
/// refusal, or a pass that ran out of its own deadline or lost its connection while the node was
/// still busy starting. Such a read wrote nothing, so repeating it has no unknown commit.
fn startup_read_unanswered(error: &DurabilityError) -> bool {
    use crate::durability::SqlxFailureClass;
    checkout_outcome(error).is_some()
        || matches!(
            error,
            DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::Database(
                    SqlxFailureClass::RetryableStatement | SqlxFailureClass::Transport
                )
        )
}

/// Retries only a read-only step that got no answer ([`startup_read_unanswered`]); every other
/// error stays fatal. Startup callers use the bound from `AdmissionRetryBudget::for_initial_read`.
pub async fn read_startup_owner<T>(
    budget: &AdmissionRetryBudget<'_>,
    mut read: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    loop {
        match read().await {
            Err(error)
                if startup_read_unanswered(&error)
                    && budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await => {}
            result => return result,
        }
    }
}
