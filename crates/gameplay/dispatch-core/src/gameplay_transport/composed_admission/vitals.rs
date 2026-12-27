//! Core part of `gameplay_transport::composed_admission::vitals`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::ConnectionIdentifiers;
use super::*;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn observe_house_actor_vitals(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        let session = fence.game_session_id;
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        if !states.current_cooldown_transport(actor, session, fence.connection_generation.get()) {
            return None;
        }
        self.refresh_house_wheel_vitals(&runtime, &mut states, actor, fence);
        states.house_vitals(&runtime, actor, session, fence)
    }

    pub async fn await_current_join_transport(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<tokio::sync::MutexGuard<'_, actor_spell::ChannelSpellStates>> {
        let session = admitted.game_session_id;
        let generation = admitted.continuity.connection_generation;
        loop {
            let decision = {
                let (runtime, states) = self.runtime_with_spell_states().await;
                // An evicted generation entry defaults to the fresh generation.
                // Require exact runtime custody even when that lookup agrees.
                if states.cooldown_transport_generation(actor, session) != generation
                    || (runtime.player_control_facts(actor, session).is_err()
                        && runtime.house_actor_state(actor, session).is_err())
                {
                    return None;
                }
                let Some(decision) = states.transport_view_pause(actor, session, generation) else {
                    return Some(states);
                };
                decision
            };
            super::connection::join_leaf_wait(crate::durability::ROOT_RECOVERY_WINDOW, decision)
                .await?;
        }
    }
}
