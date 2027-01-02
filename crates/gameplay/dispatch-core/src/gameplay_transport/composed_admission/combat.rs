//! Core part of `gameplay_transport::composed_admission::combat`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn runtime_with_combat_states(
        &self,
    ) -> (
        RuntimeGuard<'_, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, actor_spell::ChannelSpellStates>,
        tokio::sync::MutexGuard<'_, super::attack::ChannelAttackStates>,
    ) {
        // A queued attack waiter keeps its turn if it can take the earlier
        // ATTACK-1b locks without waiting.
        let wait = wait_runtime(RuntimeUser::Combat);
        loop {
            let (runtime, spells) = self.lock_runtime_and_spell_states().await;
            if let Ok(attack) = self.states.attack.try_lock() {
                return (wait.held(runtime), spells, attack);
            }
            drop(spells);
            drop(runtime);
            let attack = self.states.attack.lock().await;
            if let Ok(runtime) = self.runtime.try_lock()
                && let Ok(spells) = self.states.spell_states.try_lock()
            {
                return (wait.held(runtime), spells, attack);
            }
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn set_fight_modes(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        modes: oteryn_protocol_oteryn::attack::FightModes,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        let (runtime, states, mut attack) = self.runtime_with_combat_states().await;
        if states.get(&runtime, actor, game_session_id).is_some()
            && attack.set_modes(&runtime, actor, game_session_id, modes)
        {
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
        } else {
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected
        }
    }
}
