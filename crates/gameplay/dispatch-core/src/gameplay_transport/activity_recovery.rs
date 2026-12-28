//! Core part of `gameplay_transport::activity_recovery`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn note_activity_input(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1)
        {
            return Ok(());
        }
        let (Some(fence), Some(controller)) = (admitted.item_fence, admitted.controller) else {
            return Err(crate::durability::DurabilityError::SessionUseAuthorization(
                GameSessionUseAuthorizationErrorV1::StaleAuthority,
            ));
        };
        // Re-prove the same transport/fences on every idempotent attempt, retaining
        // the distinction between a transient holder failure and a lost fence.
        let budget = super::AdmissionRetryBudget::for_foreground_command(self.root)?;
        budget
            .retry_input_guard(async || {
                ActivityHandoffOwner::new(self.root.clone())
                    .note_transfer_input(self.holder, fence, controller.transport)
                    .await
                    .map_err(|error| match error {
                        // `retry_input_guard` keeps an unknown commit outcome distinct.
                        crate::durability::DurabilityError::Database(
                            crate::durability::SqlxFailureClass::RetryableStatement,
                        ) => crate::durability::DurabilityError::RootNotReady,
                        other => other,
                    })
            })
            .await
    }
}

pub fn projection_refusal(
    error: crate::durability::DurabilityError,
) -> super::connection::AdmissionRefusal {
    match error {
        error if error.is_holder_unavailable() => super::connection::AdmissionRefusal::Unavailable,
        _ => super::connection::AdmissionRefusal::Rejected,
    }
}
