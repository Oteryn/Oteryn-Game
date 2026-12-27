//! Qualify a private Soulpit child of the activated full World bundle.
use super::super::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::durability::activity_handoff::ActivityRefusal;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn ensure_soulpit_template_runtime(
        &self,
        retry: &AdmissionRetryBudget<'_>,
    ) -> Result<(), ActivityRefusal> {
        self.activities()
            .ensure_soulpit_template_runtime(retry)
            .await
    }
}
