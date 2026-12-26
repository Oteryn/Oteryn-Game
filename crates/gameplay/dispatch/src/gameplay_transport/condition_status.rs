//! C08: project the admitted actor's live conditions and timed equipment.
#[cfg(test)]
#[allow(unused_imports)]
use super::actor_spell::ChannelSpellStates;
use super::capabilities::OfferedCapability;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::GameSessionId;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_domain::domain::condition::ConditionType;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::condition_status::ActiveCondition;
use oteryn_protocol_oteryn::condition_status::CAPABILITY_CONDITION_STATUS_V1;

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_CONDITION_STATUS_V1)
        .collect()
}
macro_rules! authority_methods {
    () => {
        fn condition_status_available(&self) -> bool {
            false
        }
        fn condition_status_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn condition_status_available(&self) -> bool {
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .is_some()
        }
        async fn condition_status_query(
            &self,
            admitted: connection::AdmittedSession,
            _command_id: u64,
        ) -> Option<Vec<u8>> {
            self.condition_status_page(admitted).await
        }
    };
}
pub(super) use composed_methods;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::condition_status::snapshot;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::condition_status::{
    append, catalogue, merge,
};

#[cfg(test)]
mod tests {
    use super::super::actor_spell::tests::{FACTS, runtime_with_player};
    use super::*;
    use oteryn_simulation_determinism::SemanticTimeMicros;

    #[test]
    fn condition_status_owner_projects_live_gate_then_expiry_and_rejects_stale_session()
    -> Result<(), String> {
        let (runtime, actor, session) = runtime_with_player(0x7b);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                FACTS,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .ok_or("initialize")?;
        super::super::actor_spell::tests::gate_player(&mut states, actor, session, "muted");
        let live = snapshot(&runtime, &states, actor, session, 1_000_000).ok_or("live status")?;
        assert_eq!(
            live.conditions,
            vec![ActiveCondition {
                icon: 24,
                sub_id: 0,
                remaining_ms: 9_000
            }]
        );
        assert_eq!(
            snapshot(&runtime, &states, actor, session, 10_000_000)
                .ok_or("expired")?
                .conditions,
            []
        );
        let mut stale_id = *session.as_bytes();
        stale_id[15] ^= 1;
        let stale = GameSessionId::decode(&stale_id).map_err(|e| format!("{e:?}"))?;
        assert!(snapshot(&runtime, &states, actor, stale, 1_000_000).is_none());
        Ok(())
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod srx3_source_marker_tests {
    use super::*;
    #[test]
    fn srx3_source_marker_cannot_be_truncated_into_player_condition_status() {
        assert_eq!(catalogue(ConditionType::SpellRegeneration(88_888)), None);
        assert_eq!(
            catalogue(ConditionType::SpellRegeneration(1)),
            Some((21, 1))
        );
    }
}
