//! Registers the private channels of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::private_channel_world::ExtendedChannelList;
use oteryn_protocol_oteryn::chat::ChatIntentResult;
use oteryn_protocol_oteryn::chat::private_channel::{ChatChannelList, PrivateChannelIntent};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn private_channel_admit(&self, admitted: AdmittedSession, selected: bool) {
        self.social()
            .private_channel_admit(admitted, selected)
            .await
    }

    pub(super) async fn private_channel_command(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        intent: &PrivateChannelIntent,
    ) -> Option<ChatIntentResult> {
        self.social()
            .private_channel_command(admitted, command_id, intent)
            .await
    }

    pub(super) async fn private_channel_list(
        &self,
        admitted: AdmittedSession,
    ) -> Option<ChatChannelList> {
        self.social().private_channel_list(admitted).await
    }

    pub(super) async fn private_channel_list_extended(
        &self,
        admitted: AdmittedSession,
    ) -> ExtendedChannelList {
        self.social().private_channel_list_extended(admitted).await
    }
}
