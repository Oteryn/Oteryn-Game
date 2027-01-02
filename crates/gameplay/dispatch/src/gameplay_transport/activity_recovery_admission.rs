//! Reauthenticate a retained, unused activity successor without recreating its
//! actor or granting ordinary reconnect protection. The durable owner validates
//! S2 evidence; this adapter owns only the existing native state and socket gap.
use super::connection::{AdmissionRefusal, AdmittedSession, ResumeAttempt};
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::activity_recovery_admission::NativeActivityRecovery;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::activity_recovery_admission::{RECOVERY_COMMITTED_TEST_BARRIER, RECOVERY_LOCK_TEST_BARRIER, RecoveryCommittedTestBarrier};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) fn abandoned_activity_recoveries(
        &self,
    ) -> Vec<(Vec<u8>, Arc<NativeActivityRecovery>)> {
        self.activities().abandoned_activity_recoveries()
    }

    pub(super) async fn recover_activity_session(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        attempt: &ResumeAttempt<'_>,
    ) -> Result<Option<AdmittedSession>, AdmissionRefusal> {
        self.activities()
            .recover_activity_session(budget, attempt)
            .await
    }

    #[cfg(test)]
    pub(super) async fn reconcile_abandoned_activity_recovery(
        &self,
        pending: Arc<NativeActivityRecovery>,
    ) {
        self.activities()
            .reconcile_abandoned_activity_recovery(pending)
            .await;
    }
}
