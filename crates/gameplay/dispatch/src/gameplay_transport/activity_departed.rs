//! Complete a departed Instance through its current origin Channel owner.
//! A missing native directory is never proof of loss. The durable activity
//! owner supplies that proof; ordinary fresh admission recreates playable state.
use super::ComposedFreshAdmission;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::activity_departed::{
    DEPARTED_RETURN_COMMITTED_TEST_BARRIER, DepartedReturnCommittedTestBarrier,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn recover_departed_activity_pass(&self) -> Result<(), ()> {
        self.activities().recover_departed_activity_pass().await
    }
}
