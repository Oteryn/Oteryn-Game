//! Registers the party commands of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
pub use oteryn_gameplay_dispatch_social::gameplay_transport::party_command::SessionPartyView;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::party_command::{
    FAIL_PARTY_HUNT_INLINE_RECEIPT_READ, FULL_PARTY_HUNT_HANDLES, LOSE_PARTY_HUNT_COMMIT_ACK,
    PARTY_HUNT_BUSY_RETRY, party_member_handle,
};
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::party_command::{
    is_unavailable, party_notice_fence, party_notice_handle,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn party_wire_command(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
        view: &mut SessionPartyView,
    ) -> Option<Vec<u8>> {
        self.social()
            .party_wire_command(admitted, command_id, command_type, payload, view)
            .await
    }
}
