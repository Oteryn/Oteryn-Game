//! Core part of `gameplay_transport::connection_source`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::channel_states::ChannelSessionStates;
use crate::durability::platform_streams::ip_ban_wire::ConnectionSource;
use crate::durability::platform_streams::ip_ban_wire::SourceAddress;

tokio::task_local! {
    pub static PEER: SourceAddress;
}

impl ChannelSessionStates {
    /// Work outside an accepted connection has no peer, so an enabled profile refuses it.
    pub fn connection_source(&self) -> ConnectionSource {
        if self.ip_ban_enabled {
            ConnectionSource::Checked(PEER.try_with(|peer| *peer).ok())
        } else {
            ConnectionSource::Unchecked
        }
    }
}
