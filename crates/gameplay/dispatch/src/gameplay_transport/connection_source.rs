//! The trusted origin of one connection: the peer its socket was accepted from, and nothing a
//! client or a forwarding header says. It is scoped to the connection's own future, which runs
//! bootstrap, resume and their durable commits, and is never written to a log.
use super::channel_states::ChannelSessionStates;
use crate::durability::platform_streams::ip_ban_wire::{ConnectionSource, SourceAddress};
use std::{future::Future, net::SocketAddr};

tokio::task_local! {
    static PEER: SourceAddress;
}

/// Run one accepted connection with its peer as evidence.
pub(super) fn accepted_from<F: Future>(
    peer: SocketAddr,
    connection: F,
) -> impl Future<Output = F::Output> {
    PEER.scope(SourceAddress::of_peer(peer.ip()), connection)
}

impl ChannelSessionStates {
    /// Work outside an accepted connection has no peer, so an enabled profile refuses it.
    pub(super) fn connection_source(&self) -> ConnectionSource {
        if self.ip_ban_enabled {
            ConnectionSource::Checked(PEER.try_with(|peer| *peer).ok())
        } else {
            ConnectionSource::Unchecked
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_accepted_peer_is_evidence_and_activities_keep_the_gate() {
        let states = ChannelSessionStates::default();
        assert!(matches!(
            states.for_activity().connection_source(),
            ConnectionSource::Unchecked
        ));
        let states = ChannelSessionStates {
            ip_ban_enabled: true,
            ..Default::default()
        };
        assert!(matches!(
            states.connection_source(),
            ConnectionSource::Checked(None)
        ));
        let mapped = SocketAddr::from(([0, 0, 0, 0, 0, 0xffff, 0xc633, 0x6407], 7172));
        accepted_from(mapped, async {
            let source = states.for_activity().connection_source();
            assert!(
                matches!(source, ConnectionSource::Checked(Some(peer)) if peer.literal() == "198.51.100.7")
            );
            assert!(
                !format!("{source:?}").contains("198.51.100.7"),
                "a debug line must not carry the address"
            );
        })
        .await;
    }
}
