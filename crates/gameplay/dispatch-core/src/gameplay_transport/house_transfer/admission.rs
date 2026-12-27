//! Core part of `gameplay_transport::house_transfer::admission`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod source_progression;

use super::ConnectionIdentifiers;
use super::*;
use crate::durability::DurabilityError;
use crate::foundation::GameSessionState;
use crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn note_house_input(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::SqlxFailureClass;
        if let (Some(actor), Some(fence), Some(controller)) = (
            admitted.runtime_actor,
            admitted.item_fence,
            admitted.controller,
        ) && matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
            && actor.runtime_scope() == fence.runtime_scope
        {
            let budget =
                super::super::house_query::host::AdmissionRetryBudget::for_foreground_command(
                    self.root,
                )?;
            let (current, _) = budget
                .retry_command_guard(async || {
                    FreshAdmissionStore::from_root(self.root.clone())
                        .current_session_at(admitted.game_session_id)
                        .await
                })
                .await?;
            return if super::super::house_query::host::item_fence_of(current) == Some(fence)
                && current.session_state() == GameSessionState::Active
                && current.current_transport() == Some(controller.transport)
            {
                Ok(())
            } else {
                Err(DurabilityError::SessionUseAuthorization(
                    GameSessionUseAuthorizationErrorV1::StaleAuthority,
                ))
            };
        }
        if !admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1)
        {
            return Ok(());
        }
        let (Some(fence), Some(controller)) = (admitted.item_fence, admitted.controller) else {
            return Err(DurabilityError::SessionUseAuthorization(
                GameSessionUseAuthorizationErrorV1::StaleAuthority,
            ));
        };
        // Re-prove the fences and transport on each retry of the idempotent marker.
        let budget = super::super::house_query::host::AdmissionRetryBudget::for_foreground_command(
            self.root,
        )?;
        budget
            .retry_input_guard(async || {
                self.root
                    .note_house_transfer_input(self.holder, fence, controller.transport)
                    .await
                    .map_err(|error| match error {
                        DurabilityError::Database(SqlxFailureClass::RetryableStatement) => {
                            DurabilityError::RootNotReady
                        }
                        _ => error,
                    })
            })
            .await
    }
}
