//! Default-constructed Channel session state owned by the gameplay transport.

#[cfg(test)]
#[allow(unused_imports)]
use super::connection::AdmittedSession;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::GameSessionId;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::channel_states::ChannelSessionStates;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, WorldId};

    #[tokio::test]
    async fn transferring_lost_session_wakes_both_registered_waiters() {
        fn uuid_v7(tag: u8) -> [u8; 16] {
            let mut bytes = [tag; 16];
            bytes[6] = 0x70 | (tag & 0x0f);
            bytes[8] = 0x80 | (tag & 0x3f);
            bytes
        }
        let source = ChannelSessionStates::default();
        let destination = ChannelSessionStates::default();
        let world = WorldId::decode(&uuid_v7(1)).expect("world");
        let channel = ChannelId::decode(&uuid_v7(2)).expect("channel");
        let old = GameSessionId::decode(&uuid_v7(3)).expect("old session");
        let session = |game_session_id| AdmittedSession {
            game_session_id,
            world_id: world,
            channel_id: channel,
            runtime_actor: None,
            first_entry: super::super::connection::FirstEntryOutcome::Positioned,
            controller: None,
            continuity: super::super::connection::SessionContinuity::FRESH,
            item_fence: None,
        };
        source
            .insert_lost(session(old))
            .expect("insert lost session");
        let mut source_notified = std::pin::pin!(source.lost_changed.notified());
        source_notified.as_mut().enable();
        let mut destination_notified = std::pin::pin!(destination.lost_changed.notified());
        destination_notified.as_mut().enable();
        destination
            .lost
            .lock()
            .expect("destination lost map")
            .reserve(1);
        source
            .transfer_lost_to(
                &destination,
                old,
                session(GameSessionId::decode(&uuid_v7(4)).expect("new session")),
            )
            .expect("transfer lost session");
        for notified in [source_notified, destination_notified] {
            tokio::time::timeout(std::time::Duration::from_millis(50), notified)
                .await
                .expect("lost transfer notification");
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod revocation_policy_tests {
    use super::ChannelSessionStates;

    #[test]
    fn revocation_freshness_policy_survives_activity_scope() {
        assert!(
            !ChannelSessionStates::default()
                .for_activity()
                .security_revocation_stream_enabled
        );
        let states = ChannelSessionStates {
            security_revocation_stream_enabled: true,
            ..Default::default()
        };
        assert!(states.for_activity().security_revocation_stream_enabled);
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod enforcement_policy_tests {
    use super::ChannelSessionStates;
    #[test]
    fn enforcement_flag_defaults_off_and_survives_activity_scope() {
        assert!(
            !ChannelSessionStates::default()
                .for_activity()
                .platform_enforcement_enabled
        );
        let states = ChannelSessionStates {
            platform_enforcement_enabled: true,
            ..Default::default()
        };
        assert!(states.for_activity().platform_enforcement_enabled);
    }
}
