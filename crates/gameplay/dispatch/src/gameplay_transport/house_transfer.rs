//! Same-node House transfers on the composed owner and the existing native carrier.
use super::house_query::host::AdmittedSession;
use super::house_query::host::ComposedFreshAdmission;
use crate::durability::fresh_admission::FreshAdmissionStore;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::house_transfer::current_house_actor;
#[path = "house_transfer/admission.rs"]
mod admission;
#[cfg(test)]
pub(super) use admission::{SAVED_HOUSE_JOIN_BARRIER, SavedHouseJoinBarrier, SavedHouseJoinPause};
#[path = "house_transfer/movement.rs"]
mod movement;
#[cfg(test)]
pub(super) use movement::HOUSE_STEP_PREPARED_LANE;
#[cfg(test)]
pub(super) use movement::{HOUSE_RESUME_COLLISION_BUSY, HOUSE_STEP_BUSY};
pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::TransferResult;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::{
    HOUSE_CHECKOUT_BARRIER, HOUSE_CLOCK_BARRIER, HOUSE_TRANSFER_COMMIT_UNKNOWN,
    HOUSE_TRANSFER_LOST_RESPONSES, HouseCheckoutBarrier, HouseTransferLostResponses,
    RECOVERED_HOUSE_TEST_BARRIER, RecoveredHouseTestBarrier,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::{
    channel_entry_continuity, handoff_continuity,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn transfer_house(
        &self,
        admitted: AdmittedSession,
        command: u64,
        body: &[u8],
    ) -> Option<(Option<AdmittedSession>, Vec<u8>)> {
        self.house().transfer_house(admitted, command, body).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn recover_transferred_house(
        &self,
        candidate: crate::durability::house_transfer::HouseTransferRecovery,
        attempt: &super::house_query::host::ResumeAttempt<'_>,
    ) -> Result<Option<AdmittedSession>, super::house_query::host::AdmissionRefusal> {
        self.house()
            .recover_transferred_house(candidate, attempt)
            .await
    }

    pub(super) async fn install_recovered_house(
        &self,
        recovered: crate::durability::house_transfer::HouseTransferRecovery,
        pending: AdmittedSession,
    ) -> Result<AdmittedSession, super::house_query::host::AdmissionRefusal> {
        self.house()
            .install_recovered_house(recovered, pending)
            .await
    }
}
