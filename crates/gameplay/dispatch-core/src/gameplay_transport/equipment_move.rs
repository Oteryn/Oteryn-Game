//! Core part of `gameplay_transport::equipment_move`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::item_ref_admission::pinned_index;
use super::timed_item_clock::ClockCheckpointError;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::ChannelRuntimeV1;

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

/// The pre-durable checks of one move, under the caller's runtime lock: a living actor with no
/// pending spell commit, and a Channel content pin that is the generation whose policies decide
/// the move. `None` refuses it before any durable read.
pub fn native_for_move<'g>(
    runtime: &ChannelRuntimeV1,
    generation: Option<&'g crate::content::ActiveGeneration>,
    dead: bool,
    pending_spell_commit: bool,
) -> Option<&'g NativeGameplayState> {
    if dead || pending_spell_commit {
        return None;
    }
    pinned_index(runtime, generation)?;
    let native = generation?.native_gameplay()?;
    (native.source_digest() == runtime.content_pin().server_artifact_digest()).then_some(native)
}
