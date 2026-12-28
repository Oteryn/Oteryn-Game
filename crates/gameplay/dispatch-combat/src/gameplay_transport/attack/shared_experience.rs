#[cfg(test)]
use crate::foundation::GameSessionId;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
#[cfg(test)]
use oteryn_simulation_determinism::SemanticTimeMicros;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::attack::shared_experience::aggressive_monster;

#[cfg(test)]
#[allow(clippy::expect_used)]
mod shared_experience_activity_tests {
    use super::*;
    use crate::foundation::{CharacterId, CharacterLease};

    #[test]
    fn activity_uses_current_native_lease_and_two_minute_window_without_future_credit() {
        let (mut runtime, actor, session) =
            oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_player(0x71);
        let mut raw = [1; 16];
        raw[6] = 0x70;
        raw[8] = 0x80;
        let character = CharacterId::decode(&raw).expect("character");
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(character, 7).expect("lease"),
            )
            .expect("bind");
        let mut states = ChannelAttackStates::default();
        assert!(states.prepare_shared_experience_record(&runtime, actor, session));
        let at = SemanticTimeMicros::from_micros(2_000_000);
        let index = states.index(actor, session).expect("entry");
        assert!(states.entries[index].record_shared_experience_activity(&runtime, at));
        assert!(!states.shared_experience_active(
            &runtime,
            actor,
            session,
            SemanticTimeMicros::from_micros(1_999_999)
        ));
        assert!(states.shared_experience_active(
            &runtime,
            actor,
            session,
            SemanticTimeMicros::from_micros(122_000_000)
        ));
        assert!(!states.shared_experience_active(
            &runtime,
            actor,
            session,
            SemanticTimeMicros::from_micros(122_000_001)
        ));
        let mut successor_bytes = [3; 16];
        successor_bytes[6] = 0x70;
        successor_bytes[8] = 0x80;
        let successor = GameSessionId::decode(&successor_bytes).expect("successor session");
        runtime
            .rebind_player_session(
                actor,
                session,
                successor,
                CharacterLease::new(character, 8).expect("new lease"),
            )
            .expect("native successor rebind");
        assert!(
            !states.shared_experience_active(&runtime, actor, session, at),
            "retained activity is not new lease evidence"
        );
    }

    #[test]
    fn unbound_actor_has_no_activity_and_out_of_order_event_does_not_rewind_it() {
        let (mut runtime, actor, session) =
            oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_player(0x72);
        let mut states = ChannelAttackStates::default();
        let entry = states.entry(&runtime, actor, session).expect("entry");
        assert!(
            !entry.record_shared_experience_activity(&runtime, SemanticTimeMicros::from_micros(20))
        );
        let mut raw = [2; 16];
        raw[6] = 0x70;
        raw[8] = 0x80;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(CharacterId::decode(&raw).expect("character"), 1)
                    .expect("lease"),
            )
            .expect("bind");
        assert!(
            entry.record_shared_experience_activity(&runtime, SemanticTimeMicros::from_micros(20))
        );
        assert!(
            !entry.record_shared_experience_activity(&runtime, SemanticTimeMicros::from_micros(19))
        );
        assert!(states.shared_experience_active(
            &runtime,
            actor,
            session,
            SemanticTimeMicros::from_micros(20)
        ));
        for observed in [21, 22, 120_000_021] {
            let activity = states
                .committed_shared_experience_activity(
                    &runtime,
                    actor,
                    session,
                    SemanticTimeMicros::from_micros(observed),
                )
                .expect("current native observation");
            assert_eq!(
                activity.original_event_at,
                SemanticTimeMicros::from_micros(20)
            );
            assert_eq!(
                activity.observed_at,
                SemanticTimeMicros::from_micros(observed)
            );
        }
        assert!(!states.shared_experience_active(
            &runtime,
            actor,
            session,
            SemanticTimeMicros::from_micros(120_000_021),
        ));
    }
}
