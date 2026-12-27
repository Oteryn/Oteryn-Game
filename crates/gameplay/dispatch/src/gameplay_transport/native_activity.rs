//! The native half of the shared activity handoff.
//!
//! Durable receipts decide whether identities changed. This owner freezes the
//! actual source actors, reserves actual destination slots, and retains both the
//! physical token and the moved live spell state while COMMIT is uncertain. No
//! runtime lock is held across SQL. Cancellation cannot drop an extracted player.

use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::durability::activity_handoff::ActivityEnterRequest;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::native_activity::refresh_activity_accounts;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::native_activity::srx3_faults;
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::native_activity::{
    NativeActivityError, boss_room_native_ready,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    NativeActivityCommit, NativeActivityOutcome,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn prune_refused_activity_attempts(
        &self,
        policy: super::activity_runtime::ActivityRefusalPrune,
    ) -> Result<(), ()> {
        self.activities()
            .prune_refused_activity_attempts(policy)
            .await
    }

    pub(super) async fn settle_native_activity_connection(
        &self,
        admitted: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        self.activities()
            .settle_native_activity_connection(admitted)
            .await
    }

    pub(super) fn publish_activity_commit(&self, commit: &NativeActivityCommit) -> Result<(), ()> {
        self.activities().publish_activity_commit(commit)
    }
    pub(super) async fn retry_native_activity(
        &self,
        admitted: AdmittedSession,
        command: u64,
        activity_key: &str,
    ) -> Result<Option<NativeActivityOutcome>, NativeActivityError> {
        self.activities()
            .retry_native_activity(admitted, command, activity_key)
            .await
    }

    /// Boss wire payload remains bound to its original source command when
    /// the two literal onUseExtra callbacks are evaluated under native owners.
    pub(super) async fn enter_native_boss_activity(
        &self,
        request: ActivityEnterRequest,
        wire: [u8; 32],
    ) -> Result<NativeActivityOutcome, NativeActivityError> {
        self.activities()
            .enter_native_boss_activity(request, wire)
            .await
    }

    pub(super) async fn enter_native_soulpit(
        &self,
        request: ActivityEnterRequest,
        entry: crate::durability::soulpit::SoulpitEntryRequest,
    ) -> Result<NativeActivityOutcome, ()> {
        self.activities().enter_native_soulpit(request, entry).await
    }
    pub(super) async fn retry_native_soulpit(
        &self,
        admitted: AdmittedSession,
        command: u64,
        intent: &[u8],
    ) -> Result<Option<NativeActivityOutcome>, ()> {
        self.activities()
            .retry_native_soulpit(admitted, command, intent)
            .await
    }
}
