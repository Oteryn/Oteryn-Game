//! Logged-in transport for signed operators. Negotiation carries bytes, never authority.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::foundation::GameSessionId;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::staff::staff_mute_end_is_active;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::staff::test_clock;
use oteryn_protocol_oteryn::staff as wire;
use std::time::Duration;

pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: AdmittedSession,
    command: u32,
    payload: &[u8],
) -> StaffReply {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_STAFF_V1)
        || !matches!(
            command,
            wire::COMMAND_TYPE_STAFF_REQUEST | wire::COMMAND_TYPE_STAFF_RECEIPT
        )
    {
        return StaffReply::Rejected;
    }
    tokio::time::timeout(
        Duration::from_secs(10),
        authority.staff_command(
            admitted,
            command == wire::COMMAND_TYPE_STAFF_RECEIPT,
            payload,
        ),
    )
    .await
    .unwrap_or(StaffReply::Unknown)
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn staff_mute_wait(&self, session: GameSessionId) -> Option<u32> {
        self.owners.staff_mute_wait(session).await
    }

    pub(super) async fn private_channel_mute_wait(&self, session: GameSessionId) -> Option<u32> {
        self.owners.private_channel_mute_wait(session).await
    }
}

macro_rules! composed_methods {
    () => {
        async fn staff_command(
            &self,
            admitted: crate::gameplay_transport::connection::AdmittedSession,
            receipt: bool,
            payload: &[u8],
        ) -> crate::gameplay_transport::StaffReply {
            self.execute_staff(admitted, receipt, payload).await
        }
    };
}
pub(super) use composed_methods;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::staff::StaffReply;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::staff::platform_enforcement_enabled;
