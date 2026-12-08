//! Journal authenticated migration requests that are refused before issuance.
use super::*;

impl<T: Transport + Clone, S: NonceStore + IdempotencyStore, C: Clock + Clone> Agent<T, S, C> {
    pub(super) async fn journal_migration_refusal(
        &mut self,
        request: &Request,
        error: E,
    ) -> Result<Option<DeliveryEvidence>, FinishError> {
        // The signed delivery passed authentication. Record eligible preflight
        // refusals so Game can seal them using the shared no-effect ledger.
        if request.kind == Kind::Command
            && request.params.is_object()
            && [
                request.request_id.as_str(),
                request.admin_operation_id.as_str(),
            ]
            .iter()
            .all(|id| uuid::Uuid::parse_str(id).is_ok_and(|value| value.to_string() == *id))
            && matches!(
                error,
                E::AdmInvalidParams
                    | E::AdmPreviewStale
                    | E::AdmForbidden
                    | E::AdmControlMissing
                    | E::AdmRiskClassMismatch
            )
        {
            let binding = effect_command_digest(request).map_err(|_| E::AdmInvalidParams)?;
            let expires = crate::policy::timestamp(&request.expires_at).ok_or(E::AdmExpired)?;
            let deadline = tokio::time::Instant::now() + self.clock.until(expires);
            let legacy = self.journal(request, &binding, deadline).await?;
            return Ok(Some(if legacy {
                DeliveryEvidence::LegacyJournal
            } else {
                DeliveryEvidence::EffectJournal
            }));
        }
        Ok(None)
    }
}
