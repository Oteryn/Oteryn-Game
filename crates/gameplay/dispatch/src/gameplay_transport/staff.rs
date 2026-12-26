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
        self.chat_mute_wait(session, true).await
    }
    pub(super) async fn private_channel_mute_wait(&self, session: GameSessionId) -> Option<u32> {
        self.chat_mute_wait(session, false).await
    }
    async fn chat_mute_wait(
        &self,
        session: GameSessionId,
        extend_staff_wait_with_spam: bool,
    ) -> Option<u32> {
        let mut platform_wait = None;
        if platform_enforcement_enabled(self.states.platform_enforcement_enabled) {
            use super::connection::AdmissionRefusal;
            use crate::durability::DurabilityError;
            let read = async {
                let retry = super::AdmissionRetryBudget::for_foreground_command(self.root).ok()?;
                retry
                    .retry_unavailable(async || {
                        self.root
                            .platform_mute_for_session(self.character, session)
                            .await
                            .map_err(|error| match error {
                                error if error.is_holder_unavailable() || matches!(error, DurabilityError::Unavailable) || matches!(error, DurabilityError::Database(_)) || matches!(error, DurabilityError::RootPassDeadlineExceeded) => {
                                    AdmissionRefusal::Unavailable
                                }
                                _ => AdmissionRefusal::Rejected,
                            })
                    })
                    .await
                    .ok()
            }
            .await;
            // No failure is cached. The next chat command retries current truth.
            platform_wait = read
                .unwrap_or(Some(1))
                .map(|wait| wait.clamp(1, oteryn_protocol_oteryn::chat::MAX_CHAT_WAIT_SECONDS));
        }
        let staff_wait = self
            .staff_only_mute_wait(session, extend_staff_wait_with_spam)
            .await;
        match (staff_wait, platform_wait) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}
fn platform_enforcement_enabled(serving_enabled: bool) -> bool {
    #[cfg(test)]
    if let Some(enabled) = test_clock::enforcement() {
        return enabled;
    }
    serving_enabled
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
